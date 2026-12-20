//! The downloads of the search by meaning: a model with its pack and the ONNX Runtime library that
//! runs it. They are files of a GitHub release of their
//! own ([`BASE`]), made by `tools/build-reverse-model.py`; the program holds each one's size and
//! SHA-256, so nothing but those bytes is ever kept or loaded.
//!
//! They live in [`dir`], each under the start of its checksum, so that a version of Sözlük with a
//! newer model does not take the old one's files for it: it deletes them at its start, and the
//! new model is downloaded from Settings.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::download::{Counting, partial_in_use, status_of, stream_unpack, user_agent};

/// Where the files are.
const BASE: &str = "https://github.com/Kaan88/tdk-sozluk-rs/releases/download/anlamdan-1";
/// The whole of one download: the largest is about 90 MB, time for it at 13 KB/s.
const DEADLINE: Duration = Duration::from_secs(2 * 60 * 60);
/// There once the whole of a download is, and gone first when it is deleted; in [`dir`].
const CHOSEN: &str = "model";

/// One file: gzip'd in the release (`<name>.gz`, `gz` bytes), `size` bytes unpacked.
#[derive(Debug)]
pub struct File {
    pub name: &'static str,
    pub gz: u64,
    pub size: u64,
    pub sha256: &'static str,
}

/// A model.
#[derive(Debug)]
pub struct Model {
    pub onnx: File,
    pub pack: File,
}

include!("files_table.rs");

/// Whether this system can run a model (an Intel Mac cannot: ONNX Runtime has no build for it).
pub const SUPPORTED: bool = RUNTIME.is_some();

/// The folder of the downloads, in the app's data folder.
pub fn dir(data: &Path) -> PathBuf {
    data.join("anlamdan")
}

impl File {
    fn path(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}-{}", &self.sha256[..8], self.name))
    }
    /// In place and whole. Its bytes were checked when it was downloaded.
    fn there(&self, dir: &Path) -> bool {
        self.path(dir)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() == self.size)
    }
}

impl Model {
    fn files(&self) -> [&File; 2] {
        [&self.onnx, &self.pack]
    }
    /// Bytes to download for it on a computer that has none of it.
    pub fn download(&self) -> u64 {
        self.onnx.gz + self.pack.gz + RUNTIME.as_ref().map_or(0, |r| r.gz)
    }
    /// Bytes it takes on the disk.
    pub fn disk(&self) -> u64 {
        self.onnx.size + self.pack.size + RUNTIME.as_ref().map_or(0, |r| r.size)
    }
}

/// The model in use and where its files are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub library: PathBuf,
    pub onnx: PathBuf,
    pub pack: PathBuf,
    /// Where the vectors of meanings newer than the pack are kept.
    pub extra: PathBuf,
}

/// The model in use, when all of its files are in place.
pub fn installed(data: &Path) -> Option<Installed> {
    installed_of(&dir(data), RUNTIME.as_ref()?, &MODEL)
}

fn installed_of(dir: &Path, runtime: &File, model: &Model) -> Option<Installed> {
    let whole = dir.join(CHOSEN).is_file()
        && runtime.there(dir)
        && model.files().iter().all(|f| f.there(dir));
    whole.then(|| Installed {
        library: runtime.path(dir),
        onnx: model.onnx.path(dir),
        pack: model.pack.path(dir),
        extra: model.pack.path(dir).with_extension("extra"),
    })
}

/// Whether the library is still the bytes it was downloaded as: it is code, so it is checked
/// before each load, not only when it arrives.
pub fn library_is_whole(i: &Installed) -> bool {
    RUNTIME
        .as_ref()
        .is_some_and(|r| has_sha256(&i.library, r.sha256))
}

fn has_sha256(path: &Path, sha256: &str) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut hash = mdshared_app::update::Sha256::new();
    let mut buf = vec![0; 1 << 20];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hash.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    let hex: String = hash.finish().iter().map(|b| format!("{b:02x}")).collect();
    hex == sha256
}

/// What a download says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Bytes so far, and in all.
    Progress(u64, u64),
    Done,
    Cancelled,
    Failed(String),
}

/// Downloads the model and the library (what is there already is kept), checks them and puts them
/// in use. Blocking; `wanted` turning false stops it.
pub fn run(data: &Path, wanted: &AtomicBool, say: &dyn Fn(Event) -> bool) {
    let Some(runtime) = &RUNTIME else {
        return;
    };
    // GitHub sends a release's file on to its file server. The checksum is what is trusted.
    let agent = ureq::AgentBuilder::new()
        .user_agent(&user_agent())
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .redirects(4)
        .https_only(true)
        .build();
    let get = |f: &File| {
        agent
            .get(&format!("{BASE}/{}.gz", f.name))
            .call()
            .map(ureq::Response::into_reader)
            .map_err(status_of)
    };
    say(match fetch(&dir(data), runtime, &MODEL, wanted, say, get) {
        Ok(true) => Event::Done,
        Ok(false) => Event::Cancelled,
        Err(_) if !wanted.load(Ordering::Relaxed) => Event::Cancelled,
        Err(why) => Event::Failed(why),
    });
}

fn fetch<R: Read>(
    dir: &Path,
    runtime: &File,
    model: &Model,
    wanted: &AtomicBool,
    say: &dyn Fn(Event) -> bool,
    get: impl Fn(&File) -> Result<R, String>,
) -> Result<bool, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let missing: Vec<&File> = [runtime, &model.onnx, &model.pack]
        .into_iter()
        // What is there already is read through: a damaged file is downloaded again.
        .filter(|f| !f.there(dir) || !has_sha256(&f.path(dir), f.sha256))
        .collect();
    let total = missing.iter().map(|f| f.gz).sum();
    let allowed = || wanted.load(Ordering::Relaxed);
    let mut before = 0;
    for f in missing {
        if !allowed() || !say(Event::Progress(before, total)) {
            return Ok(false);
        }
        let part = f.path(dir).with_extension("download");
        let mut told = 0;
        let body = Counting::within(DEADLINE, get(f)?, |n| {
            if n < told + (1 << 19) {
                return true;
            }
            told = n;
            allowed() && say(Event::Progress(before + n, total))
        });
        let done = stream_unpack(body, &part, f.sha256, f.size, &allowed)
            .map_err(crate::download::Failure::why)
            .and_then(|whole| {
                if whole {
                    std::fs::rename(&part, f.path(dir)).map_err(|e| e.to_string())?;
                }
                Ok(whole)
            });
        if !matches!(done, Ok(true)) {
            let _ = std::fs::remove_file(&part);
            return done;
        }
        before += f.gz;
    }
    mdshared_app::settings::write_atomic(&dir.join(CHOSEN), model.onnx.name)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Stops using the model and deletes its files. What cannot be deleted now (Windows keeps a loaded
/// library) goes at the next start ([`clean`]).
pub fn remove(data: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(dir(data).join(CHOSEN)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    clean(data);
    Ok(())
}

/// Deletes what the model in use does not need: another version's files, what a
/// stopped download left. All of it without a model in use.
pub fn clean(data: &Path) {
    clean_of(&dir(data), installed(data).as_ref());
}

fn clean_of(dir: &Path, keep: Option<&Installed>) {
    let Ok(files) = std::fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for path in files.flatten().map(|f| f.path()) {
        let kept = keep.is_some_and(|k| {
            [&k.library, &k.onnx, &k.pack, &k.extra].contains(&&path)
                || path.file_name().is_some_and(|n| n == CHOSEN)
        });
        // Another Sözlük may be downloading here.
        let live = path.extension().is_some_and(|e| e == "download") && partial_in_use(&path, now);
        if !kept && !live {
            let _ = std::fs::remove_file(&path);
        }
    }
    if keep.is_none() {
        // Only an empty folder goes.
        let _ = std::fs::remove_dir(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sozluk-models-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn gz(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    fn file(name: &'static str) -> File {
        let mut h = mdshared_app::update::Sha256::new();
        h.update(name.as_bytes());
        let hex: String = h.finish().iter().map(|b| format!("{b:02x}")).collect();
        File {
            name,
            gz: gz(name.as_bytes()).len() as u64,
            size: name.len() as u64,
            sha256: hex.leak(),
        }
    }

    fn model(onnx: &'static str, pack: &'static str) -> Model {
        Model {
            onnx: file(onnx),
            pack: file(pack),
        }
    }

    #[test]
    fn the_published_table_is_sound() {
        assert!(MODEL.disk() > MODEL.download());
        for f in MODEL.files().into_iter().chain(&RUNTIME) {
            assert_eq!(f.sha256.len(), 64, "{}", f.name);
            assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(f.gz > 0 && f.gz < f.size);
        }
    }

    #[test]
    fn a_model_is_downloaded_checked_changed_and_removed() {
        let d = temp("fetch");
        let runtime = file("runtime.dll");
        let (a, b) = (model("a.onnx", "a.pack"), model("b.onnx", "b.pack"));
        let on = AtomicBool::new(true);
        let asked = RefCell::new(Vec::new());
        let said = RefCell::new(Vec::new());
        let say = |e| {
            said.borrow_mut().push(e);
            true
        };
        let get = |f: &File| {
            asked.borrow_mut().push(f.name);
            Ok(std::io::Cursor::new(gz(f.name.as_bytes())))
        };
        assert!(installed_of(&d, &runtime, &a).is_none());
        assert_eq!(fetch(&d, &runtime, &a, &on, &say, get), Ok(true));
        assert_eq!(*asked.borrow(), ["runtime.dll", "a.onnx", "a.pack"]);
        let total = runtime.gz + a.onnx.gz + a.pack.gz;
        assert_eq!(said.borrow()[0], Event::Progress(0, total));
        assert_eq!(said.borrow()[1], Event::Progress(runtime.gz, total));
        let first = installed_of(&d, &runtime, &a).unwrap();
        assert_eq!(std::fs::read(&first.onnx).unwrap(), b"a.onnx");

        // A later version's model: the library is there already; the first model goes.
        assert!(installed_of(&d, &runtime, &b).is_none());
        asked.borrow_mut().clear();
        assert_eq!(fetch(&d, &runtime, &b, &on, &say, get), Ok(true));
        assert_eq!(*asked.borrow(), ["b.onnx", "b.pack"]);
        let second = installed_of(&d, &runtime, &b).unwrap();
        std::fs::write(&second.extra, "x").unwrap();
        clean_of(&d, Some(&second));
        assert!(!first.onnx.exists() && first.library.exists() && second.extra.exists());

        // Being deleted, with files that could not go yet, and a damaged file: as good as none.
        std::fs::remove_file(d.join(CHOSEN)).unwrap();
        assert!(installed_of(&d, &runtime, &b).is_none());
        std::fs::write(d.join(CHOSEN), "").unwrap();
        assert!(installed_of(&d, &runtime, &b).is_some());
        std::fs::write(&second.pack, "").unwrap();
        assert!(installed_of(&d, &runtime, &b).is_none());
        clean_of(&d, None);
        assert!(!d.exists());
    }

    #[test]
    fn a_wrong_or_stopped_download_leaves_nothing_in_use() {
        let d = temp("stopped");
        let (runtime, model) = (file("runtime.dll"), model("a.onnx", "a.pack"));
        let on = AtomicBool::new(true);
        let wrong = |_: &File| Ok(std::io::Cursor::new(gz(b"other bytes")));
        assert!(fetch(&d, &runtime, &model, &on, &|_| true, wrong).is_err());
        assert!(
            fetch(&d, &runtime, &model, &on, &|_| true, |_| {
                Err::<&[u8], _>("HTTP 404".into())
            })
            .is_err()
        );
        let off = AtomicBool::new(false);
        let get = |f: &File| Ok(std::io::Cursor::new(gz(f.name.as_bytes())));
        assert_eq!(fetch(&d, &runtime, &model, &off, &|_| true, get), Ok(false));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        assert!(installed_of(&d, &runtime, &model).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Gives a few bytes, and the download is stopped, as by the card's button.
    struct Stopped<'a>(&'a AtomicBool, std::io::Cursor<Vec<u8>>);

    impl Read for Stopped<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(16);
            self.0.store(false, Ordering::Relaxed);
            self.1.read(&mut buf[..n])
        }
    }

    #[test]
    fn a_download_stopped_in_the_middle_of_a_file_leaves_nothing() {
        let d = temp("middle");
        let (runtime, model) = (file("runtime.dll"), model("a.onnx", "a.pack"));
        let on = AtomicBool::new(true);
        let asked = std::cell::Cell::new(0);
        let get = |f: &File| {
            asked.set(asked.get() + 1);
            Ok(Stopped(&on, std::io::Cursor::new(gz(f.name.as_bytes()))))
        };
        assert_eq!(fetch(&d, &runtime, &model, &on, &|_| true, get), Ok(false));
        // It had begun, and no other file was asked for.
        assert_eq!(asked.get(), 1);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
