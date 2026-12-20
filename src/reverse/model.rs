//! The sentence model behind the search by meaning: it splits a text into word pieces ([`Pieces`]),
//! runs the model on ONNX Runtime and gives the text's vector, shortened to the [`Pack`]'s numbers.
//!
//! ONNX Runtime is a library downloaded with the model ([`super::files`]) and loaded at run time, so
//! nothing of it is in the program. Everything runs on this computer.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;
use unicode_normalization::UnicodeNormalization;

#[cfg(any(windows, target_os = "macos"))]
use crate::lang::tl;

/// The start of a pack.
const MAGIC: &[u8; 8] = b"SZPACK1\0";
/// `<s>`, `<pad>`, `</s>` and `<unk>` come first; they are not looked for in a text.
const SPECIAL: usize = 4;
const START: i64 = 0;
const PAD: i64 = 1;
const END: i64 = 2;
const UNKNOWN: i64 = 3;
/// The most pieces of one text the model reads; the rest is left out.
const MAX_PIECES: usize = 96;

/// What goes with a model (`tools/build-reverse-model.py` writes it): its word pieces, the
/// projection that shortens its vectors, and the vector of every meaning of the dictionary it was
/// made from, by [`hash`] of the meaning's text.
///
/// The file: [`MAGIC`]; the number of pieces, the model's numbers a vector, the shortened numbers,
/// the number of vectors (u32 each, little-endian); per piece its length (u16), score (f32) and
/// UTF-8; the mean (f32 each); the projection (f32, one row per model number); the hashes (u64,
/// ascending); a scale per vector (f32); the vectors (signed bytes).
pub struct Pack {
    pieces: Pieces,
    wide: usize,
    pub dim: usize,
    mean: Vec<f32>,
    projection: Vec<f32>,
    hashes: Vec<u64>,
    scales: Vec<f32>,
    rows: Vec<i8>,
}

/// Reads little-endian values off the front of a file.
struct Cut<'a>(&'a [u8]);

impl<'a> Cut<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.bytes(N)?.try_into().ok()
    }
    fn floats(&mut self, n: usize) -> Option<Vec<f32>> {
        let b = self.bytes(n.checked_mul(4)?)?;
        Some(
            b.as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect(),
        )
    }
}

/// The number a meaning's text goes by (FNV-1a, 64 bits).
pub fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Pack {
    pub fn parse(b: &[u8]) -> Result<Pack, String> {
        Pack::cut(b).ok_or_else(|| "the model's pack does not read".to_string())
    }

    fn cut(b: &[u8]) -> Option<Pack> {
        let mut c = Cut(b);
        if c.bytes(8)? != MAGIC {
            return None;
        }
        let mut n = || Some(u32::from_le_bytes(c.array()?) as usize);
        let (count, wide, dim, vectors) = (n()?, n()?, n()?, n()?);
        if count <= SPECIAL || !(1..=4096).contains(&wide) || !(1..=wide).contains(&dim) {
            return None;
        }
        let mut pieces = HashMap::new();
        let (mut longest, mut lowest) = (0, 0.0_f64);
        for i in 0..count {
            let len = u16::from_le_bytes(c.array()?) as usize;
            let score = f64::from(f32::from_le_bytes(c.array()?));
            let piece = std::str::from_utf8(c.bytes(len)?).ok()?;
            if i >= SPECIAL {
                longest = longest.max(piece.chars().count());
                lowest = lowest.min(score);
                pieces.insert(piece.into(), (i as i64, score));
            }
        }
        let pack = Pack {
            pieces: Pieces {
                pieces,
                longest,
                unknown: lowest - 10.0,
            },
            wide,
            dim,
            mean: c.floats(wide)?,
            projection: c.floats(wide.checked_mul(dim)?)?,
            hashes: c
                .bytes(vectors.checked_mul(8)?)?
                .as_chunks::<8>()
                .0
                .iter()
                .map(|h| u64::from_le_bytes(*h))
                .collect(),
            scales: c.floats(vectors)?,
            rows: c
                .bytes(vectors.checked_mul(dim)?)?
                .iter()
                .map(|&x| x as i8)
                .collect(),
        };
        (c.0.is_empty() && pack.hashes.is_sorted()).then_some(pack)
    }

    /// The stored vector of the meaning with this [`hash`]: its bytes and their scale.
    pub fn row(&self, hash: u64) -> Option<(&[i8], f32)> {
        let i = self.hashes.binary_search(&hash).ok()?;
        Some((&self.rows[i * self.dim..(i + 1) * self.dim], self.scales[i]))
    }

    /// Lets go of the stored vectors, once they are copied out.
    pub fn drop_rows(&mut self) {
        self.hashes = Vec::new();
        self.scales = Vec::new();
        self.rows = Vec::new();
    }

    /// A vector of the model, shortened and of length one.
    fn shorten(&self, v: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0_f32; self.dim];
        for ((x, m), row) in v
            .iter()
            .zip(&self.mean)
            .zip(self.projection.chunks_exact(self.dim))
        {
            for (o, p) in out.iter_mut().zip(row) {
                *o += (x - m) * p;
            }
        }
        let norm = out.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        out.iter_mut().for_each(|x| *x /= norm);
        out
    }
}

/// A vector as signed bytes with their scale.
pub fn to_bytes(v: &[f32]) -> (Vec<i8>, f32) {
    let scale = v.iter().fold(1e-9_f32, |m, x| m.max(x.abs())) / 127.0;
    (v.iter().map(|x| (x / scale).round() as i8).collect(), scale)
}

/// The model's word pieces: each word, with a `▁` before it, is split into the pieces whose scores
/// add up highest (SentencePiece's unigram model). What no piece covers is `<unk>`.
struct Pieces {
    pieces: HashMap<Box<str>, (i64, f64)>,
    /// The longest piece, in characters.
    longest: usize,
    /// The score of a character no piece covers.
    unknown: f64,
}

impl Pieces {
    fn split(&self, text: &str) -> Vec<i64> {
        let text: String = text.nfkc().collect();
        let mut out = vec![START];
        for w in text.split_whitespace() {
            self.word(&format!("▁{w}"), &mut out);
            if out.len() >= MAX_PIECES {
                out.truncate(MAX_PIECES - 1);
                break;
            }
        }
        out.push(END);
        out
    }

    fn word(&self, w: &str, out: &mut Vec<i64>) {
        // Where each character starts, and the end.
        let at: Vec<usize> = w
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(w.len()))
            .collect();
        let n = at.len() - 1;
        // For each place, the best way there: its score, where its last piece starts, the piece.
        let mut best: Vec<Option<(f64, usize, i64)>> = vec![None; n + 1];
        best[0] = Some((0.0, 0, UNKNOWN));
        for a in 0..n {
            let Some((score, ..)) = best[a] else {
                continue;
            };
            let mut single = false;
            let mut offer = |b: usize, s: f64, id: i64| {
                if best[b].is_none_or(|(have, ..)| s > have) {
                    best[b] = Some((s, a, id));
                }
            };
            for b in a + 1..=n.min(a + self.longest) {
                if let Some(&(id, s)) = self.pieces.get(&w[at[a]..at[b]]) {
                    single |= b == a + 1;
                    offer(b, score + s, id);
                }
            }
            if !single {
                offer(a + 1, score + self.unknown, UNKNOWN);
            }
        }
        let from = out.len();
        let mut b = n;
        while b > 0 {
            let Some((_, a, id)) = best[b] else {
                break;
            };
            // Unknown characters side by side are one unknown piece.
            if id != UNKNOWN || out.len() == from || out.last() != Some(&UNKNOWN) {
                out.push(id);
            }
            b = a;
        }
        out[from..].reverse();
    }
}

/// The model, ready to turn texts into vectors.
pub struct Model {
    session: Session,
    /// Whether the model also takes `token_type_ids` (all zero here).
    types: bool,
    pub pack: Pack,
}

/// ONNX Runtime, loaded once: a process can only have one.
static RUNTIME: Mutex<Option<Environment>> = Mutex::new(None);

fn runtime(library: &Path) -> Result<Environment, String> {
    let mut have = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = &*have {
        return Ok(e.clone());
    }
    can_run()?;
    let env = ort::init_from(library)
        .map_err(|e| e.to_string())?
        .with_name("sozluk")
        .with_telemetry(false)
        .build()
        .map_err(|e| e.to_string())?;
    *have = Some(env.clone());
    Ok(env)
}

/// Whether the library can run here, and if not, what it needs: looked at before a download too, so
/// that nobody downloads what cannot run.
pub fn can_run() -> Result<(), String> {
    #[cfg(windows)]
    visual_cpp()?;
    #[cfg(target_os = "macos")]
    {
        // The published library is built for macOS 14, the app for 11.
        let said = std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output();
        let version = said.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        if version.is_ok_and(|v| older_than(&v, 14)) {
            return Err(tl(
                "macOS 14 ya da daha yenisi gerekiyor",
                "it needs macOS 14 or later",
            )
            .into());
        }
    }
    Ok(())
}

/// Whether a version ("13.6.1") is below `major`. One that does not read is not.
#[cfg(any(target_os = "macos", test))]
fn older_than(version: &str, major: u32) -> bool {
    version
        .trim()
        .split('.')
        .next()
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|v| v < major)
}

/// ONNX Runtime needs Microsoft's Visual C++ runtime, and one older than 14.40 ends the whole program
/// on its first lock instead of failing: so it is looked at before the library is loaded.
#[cfg(windows)]
fn visual_cpp() -> Result<(), String> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let name: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(
        Path::new(&root).join("System32\\msvcp140.dll").as_os_str(),
    )
    .chain([0])
    .collect();
    let query: Vec<u16> = "\\".encode_utf16().chain([0]).collect();
    // SAFETY: both names end in a zero; the buffer is as long as it was asked to be, and the
    // value read from it is used while it lives, when it is long enough to be one.
    let version = unsafe {
        let len = GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut());
        let mut info = vec![0_u8; len as usize];
        let mut value = std::ptr::null_mut();
        let mut got = 0;
        (len > 0
            && GetFileVersionInfoW(name.as_ptr(), 0, len, info.as_mut_ptr().cast()) != 0
            && VerQueryValueW(info.as_ptr().cast(), query.as_ptr(), &mut value, &mut got) != 0
            && got as usize >= size_of::<VS_FIXEDFILEINFO>())
        .then(|| {
            value
                .cast::<VS_FIXEDFILEINFO>()
                .read_unaligned()
                .dwFileVersionMS
        })
    };
    if version.is_some_and(|v| v >= (14 << 16 | 40)) {
        return Ok(());
    }
    Err(tl(
        "Microsoft Visual C++ 2015-2022 x64 çalışma zamanının güncel sürümü gerekiyor; kurup yeniden deneyin (aka.ms/vs/17/release/vc_redist.x64.exe)",
        "it needs a current Microsoft Visual C++ 2015-2022 x64 runtime; install it and try again (aka.ms/vs/17/release/vc_redist.x64.exe)",
    )
    .into())
}

impl Model {
    pub fn load(library: &Path, onnx: &Path, pack: &Path) -> Result<Model, String> {
        let pack = Pack::parse(&std::fs::read(pack).map_err(|e| e.to_string())?)?;
        let env = runtime(library)?;
        // Half the processor at most: the search runs beside the window and other programs.
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
        let session = Session::builder(&env)
            .map_err(|e| e.to_string())?
            .with_intra_threads((threads / 2).clamp(1, 8))
            .map_err(|e| e.to_string())?
            .with_intra_op_spinning(false)
            .map_err(|e| e.to_string())?
            .commit_from_file(onnx)
            .map_err(|e| e.to_string())?;
        let types = session
            .inputs()
            .iter()
            .any(|i| i.name() == "token_type_ids");
        Ok(Model {
            session,
            types,
            pack,
        })
    }

    /// The vector of a description.
    pub fn query(&mut self, text: &str) -> Result<Vec<f32>, String> {
        self.embed(&[format!("query: {text}")])?
            .pop()
            .ok_or_else(|| "the model gave no vector".into())
    }

    /// The vectors of meanings.
    pub fn meanings(&mut self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        let texts: Vec<String> = texts.iter().map(|t| format!("passage: {t}")).collect();
        self.embed(&texts)
    }

    /// The mean of what the model says of each text's pieces, shortened.
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        let split: Vec<Vec<i64>> = texts.iter().map(|t| self.pack.pieces.split(t)).collect();
        let (n, long) = (split.len(), split.iter().map(Vec::len).max().unwrap_or(0));
        if n == 0 {
            return Ok(Vec::new());
        }
        let mut ids = vec![PAD; n * long];
        let mut mask = vec![0_i64; n * long];
        for (i, s) in split.iter().enumerate() {
            ids[i * long..i * long + s.len()].copy_from_slice(s);
            mask[i * long..i * long + s.len()].fill(1);
        }
        let zeros = vec![0_i64; if self.types { n * long } else { 0 }];
        let err = |e: ort::Error| e.to_string();
        let mut inputs = ort::inputs![
            "input_ids" => TensorRef::from_array_view(([n, long], &ids[..])).map_err(err)?,
            "attention_mask" => TensorRef::from_array_view(([n, long], &mask[..])).map_err(err)?,
        ];
        if self.types {
            inputs.extend(ort::inputs![
                "token_type_ids" => TensorRef::from_array_view(([n, long], &zeros[..])).map_err(err)?,
            ]);
        }
        let out = self.session.run(inputs).map_err(err)?;
        if out.len() == 0 {
            return Err("the model gave no answer".into());
        }
        let (_, said) = out[0].try_extract_tensor::<f32>().map_err(err)?;
        let wide = self.pack.wide;
        if said.len() != n * long * wide {
            return Err("the model is not the pack's".into());
        }
        Ok(split
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mut v = vec![0.0_f32; wide];
                for piece in said[i * long * wide..].chunks_exact(wide).take(s.len()) {
                    for (a, x) in v.iter_mut().zip(piece) {
                        *a += x;
                    }
                }
                // The mean was taken of vectors of length one.
                let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
                v.iter_mut().for_each(|x| *x /= norm);
                self.pack.shorten(&v)
            })
            .collect())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn a_mac_older_than_the_library_is_told_before_the_download() {
        assert!(older_than("13.6.1\n", 14) && older_than("11.0", 14));
        assert!(!older_than("14.0", 14) && !older_than("26.1", 14));
        assert!(!older_than("", 14));
    }

    /// A pack of these pieces and meanings, whose projection keeps the first `dim` numbers.
    pub fn pack(pieces: &[(&str, f32)], wide: usize, dim: usize, of: &[(&str, &[i8])]) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        for n in [pieces.len() + SPECIAL, wide, dim, of.len()] {
            b.extend((n as u32).to_le_bytes());
        }
        let special = [("<s>", 0.0), ("<pad>", 0.0), ("</s>", 0.0), ("<unk>", 0.0)];
        for (p, s) in special.iter().chain(pieces) {
            b.extend((p.len() as u16).to_le_bytes());
            b.extend(s.to_le_bytes());
            b.extend(p.as_bytes());
        }
        b.extend(vec![0; 4 * wide]);
        for i in 0..wide {
            for j in 0..dim {
                b.extend(f32::from(u8::from(i == j)).to_le_bytes());
            }
        }
        let mut of: Vec<(u64, &[i8])> = of.iter().map(|(t, v)| (hash(t), *v)).collect();
        of.sort_unstable();
        of.iter().for_each(|(h, _)| b.extend(h.to_le_bytes()));
        of.iter()
            .for_each(|_| b.extend((1.0_f32 / 127.0).to_le_bytes()));
        for (_, v) in of {
            b.extend(v.iter().map(|&x| x as u8));
        }
        b
    }

    #[test]
    fn a_text_is_split_into_its_best_pieces() {
        let b = pack(
            &[
                ("▁", -3.0),
                ("▁kork", -4.0),
                ("u", -2.0),
                ("▁korku", -7.0),
                ("▁yer", -3.0),
                ("k", -5.0),
            ],
            2,
            2,
            &[],
        );
        let p = Pack::parse(&b).unwrap().pieces;
        // `▁kork` + `u` (-6) beats `▁korku` (-7).
        assert_eq!(p.split("korku  yer"), [0, 5, 6, 8, 2]);
        // Characters no piece covers: side by side they are one unknown piece.
        assert_eq!(p.split("yerxyk"), [0, 8, 3, 9, 2]);
        // Compatibility forms are composed first; nothing to split.
        assert_eq!(p.split("ｙｅｒ"), [0, 8, 2]);
        assert_eq!(p.split(" "), [0, 2]);
        // A long text stops at what the model reads.
        let long = p.split(&"yer ".repeat(500));
        assert_eq!(long.len(), MAX_PIECES);
        assert_eq!(long.last(), Some(&END));
    }

    #[test]
    fn a_pack_gives_a_meanings_vector_by_its_text_and_a_broken_one_does_not_read() {
        let b = pack(
            &[("▁a", -1.0)],
            3,
            2,
            &[("bir", &[127, 0]), ("iki", &[0, -127])],
        );
        let mut p = Pack::parse(&b).unwrap();
        assert_eq!(p.row(hash("bir")).unwrap().0, [127, 0]);
        assert_eq!(p.row(hash("iki")).unwrap().0, [0, -127]);
        assert!(p.row(hash("üç")).is_none());
        // Shortened to the first two numbers, of length one.
        let v = p.shorten(&[3.0, 4.0, 9.0]);
        assert!((v[0] - 0.6).abs() < 1e-6 && (v[1] - 0.8).abs() < 1e-6);
        let (bytes, scale) = to_bytes(&v);
        assert!((f32::from(bytes[0]) * scale - 0.6).abs() < 0.01 && bytes[1] == 127);
        p.drop_rows();
        assert!(p.row(hash("bir")).is_none());
        assert!(Pack::parse(b"nothing").is_err());
        for cut in [8, 20, 40, b.len() - 1] {
            assert!(Pack::parse(&b[..cut]).is_err(), "{cut}");
        }
        let mut longer = b;
        longer.push(0);
        assert!(Pack::parse(&longer).is_err());
        // As tools/build-reverse-model.py makes them.
        assert_eq!(hash("ağaç"), 0x990e_5379_a981_46ae);
    }
}
