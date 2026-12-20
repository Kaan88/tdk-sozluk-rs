//! The thread that holds the model: it loads it, gives every meaning of the index its vector (from
//! the pack, else from an earlier run, else from the model itself, a few at a time between
//! searches) and answers searches. It ends by itself after [`IDLE`] without one, or when its
//! [`Brain`] is dropped, and the model's memory goes with it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::Duration;

use super::files::{self, Installed};
use super::model::{Model, hash, to_bytes};
use super::{Engine, kind_bit};
use crate::lang::tl;

/// How long the model stays loaded after the last search.
const IDLE: Duration = Duration::from_secs(3 * 60);
/// How many meanings without a vector are given one between two looks for a search.
const BATCH: usize = 16;
/// The start of the file of vectors made here.
const MAGIC: &[u8; 8] = b"SZEXTRA1";

struct Ask {
    id: u64,
    text: String,
    /// Kept to this word type (a place in [`super::KINDS`]).
    kind: Option<usize>,
    limit: usize,
}

/// What the worker says.
#[derive(Debug)]
pub enum Said {
    /// Searches are answered from now on. Said again when the last meaning has its vector.
    Ready,
    /// The answer to the search with this number: meanings of the index, best first.
    Found(u64, Vec<i64>),
    /// Unused for [`IDLE`]: the model is gone from memory.
    Idle,
    Failed(String),
}

/// The running worker. Dropping it ends the thread.
pub struct Brain {
    tx: Sender<Ask>,
}

impl Brain {
    pub fn start(index: PathBuf, with: Installed, say: impl Fn(Said) + Send + 'static) -> Brain {
        let (tx, rx) = channel();
        std::thread::spawn(move || match run(&index, &with, &rx, &say) {
            Ok(true) => say(Said::Idle),
            Ok(false) => {}
            Err(why) => say(Said::Failed(why)),
        });
        Brain { tx }
    }

    /// Asks; an answer not yet given to an older question is not given any more. Whether the
    /// worker is there.
    pub fn ask(&self, id: u64, text: &str, kind: Option<usize>, limit: usize) -> bool {
        let text = text.to_string();
        self.tx
            .send(Ask {
                id,
                text,
                kind,
                limit,
            })
            .is_ok()
    }
}

/// The meanings' vectors, one row each, and what a search needs to know of each meaning.
struct Rows {
    dim: usize,
    ids: Vec<i64>,
    /// The word of each meaning, as a number: a word is listed once.
    words: Vec<u32>,
    /// The word types ([`kind_bit`]).
    kinds: Vec<u8>,
    scales: Vec<f32>,
    rows: Vec<i8>,
}

impl Rows {
    fn set(&mut self, i: usize, row: &[i8], scale: f32) {
        self.rows[i * self.dim..(i + 1) * self.dim].copy_from_slice(row);
        self.scales[i] = scale;
    }

    /// The meanings nearest `q`, one a word. A meaning without a vector yet (scale 0) is left out.
    fn nearest(&self, q: &[f32], kind: Option<usize>, limit: usize) -> Vec<i64> {
        let mut near: Vec<(f32, usize)> = self
            .rows
            .chunks_exact(self.dim)
            .enumerate()
            .filter(|(i, _)| {
                self.scales[*i] > 0.0 && kind.is_none_or(|k| self.kinds[*i] & kind_bit(k) != 0)
            })
            .map(|(i, row)| {
                let dot: f32 = row.iter().zip(q).map(|(&a, b)| f32::from(a) * b).sum();
                (dot * self.scales[i], i)
            })
            .collect();
        // Enough for `limit` words when several of their meanings are near.
        let keep = (limit * 8).min(near.len());
        if keep == 0 {
            return Vec::new();
        }
        near.select_nth_unstable_by(keep - 1, |a, b| b.0.total_cmp(&a.0));
        near.truncate(keep);
        near.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut seen = std::collections::HashSet::new();
        near.into_iter()
            .filter(|(_, i)| seen.insert(self.words[*i]))
            .map(|(_, i)| self.ids[i])
            .take(limit)
            .collect()
    }
}

/// `Ok(true)` when it ended for want of searches.
fn run(
    index: &Path,
    with: &Installed,
    rx: &Receiver<Ask>,
    say: &dyn Fn(Said),
) -> Result<bool, String> {
    if !files::library_is_whole(with) {
        return Err(tl(
            "indirilen dosya bozulmuş; modeli silip yeniden indirin",
            "a downloaded file is damaged; delete the model and download it again",
        )
        .into());
    }
    let docs = Engine::open(index)
        .ok_or("the index does not open")?
        .docs()?;
    let mut model = Model::load(&with.library, &with.onnx, &with.pack)?;
    let dim = model.pack.dim;
    let mut rows = Rows {
        dim,
        ids: docs.iter().map(|d| d.id).collect(),
        words: Vec::with_capacity(docs.len()),
        kinds: docs.iter().map(|d| d.kinds).collect(),
        scales: vec![0.0; docs.len()],
        rows: vec![0; docs.len() * dim],
    };
    let extra = read_extra(&with.extra, dim);
    let mut numbers: HashMap<&str, u32> = HashMap::new();
    // The texts without a vector, and the meanings each is the text of.
    let mut missing: Vec<(&str, Vec<usize>)> = Vec::new();
    let mut place: HashMap<&str, usize> = HashMap::new();
    let mut made: Vec<(u64, f32, Vec<i8>)> = Vec::new();
    for (i, d) in docs.iter().enumerate() {
        let next = numbers.len() as u32;
        rows.words
            .push(*numbers.entry(d.word.as_str()).or_insert(next));
        let h = hash(&d.text);
        if let Some((row, scale)) = model.pack.row(h) {
            rows.set(i, row, scale);
        } else if let Some((scale, row)) = extra.get(&h) {
            rows.set(i, row, *scale);
            made.push((h, *scale, row.clone()));
        } else {
            let at = *place.entry(d.text.as_str()).or_insert_with(|| {
                missing.push((d.text.as_str(), Vec::new()));
                missing.len() - 1
            });
            missing[at].1.push(i);
        }
    }
    model.pack.drop_rows();
    drop((extra, numbers, place));
    say(Said::Ready);

    let unsaved = !missing.is_empty();
    let mut missing = missing.into_iter();
    let ended = loop {
        let ask = if missing.len() == 0 {
            rx.recv_timeout(IDLE)
        } else {
            rx.try_recv().map_err(|e| match e {
                TryRecvError::Empty => RecvTimeoutError::Timeout,
                TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
            })
        };
        match ask {
            Ok(mut ask) => {
                // Only the newest question matters: the field was typed in since.
                while let Ok(newer) = rx.try_recv() {
                    ask = newer;
                }
                let q = model.query(&ask.text)?;
                say(Said::Found(ask.id, rows.nearest(&q, ask.kind, ask.limit)));
            }
            Err(RecvTimeoutError::Disconnected) => break false,
            Err(RecvTimeoutError::Timeout) if missing.len() == 0 => break true,
            Err(RecvTimeoutError::Timeout) => {
                let batch: Vec<(&str, Vec<usize>)> = missing.by_ref().take(BATCH).collect();
                let texts: Vec<&str> = batch.iter().map(|(t, _)| *t).collect();
                for ((text, of), v) in batch.iter().zip(model.meanings(&texts)?) {
                    let (row, scale) = to_bytes(&v);
                    of.iter().for_each(|&i| rows.set(i, &row, scale));
                    made.push((hash(text), scale, row));
                }
                if missing.len() == 0 {
                    write_extra(&with.extra, dim, &made);
                    say(Said::Ready);
                }
            }
        }
    };
    // Stopped before the last one: the next run goes on from here.
    if unsaved && missing.len() > 0 {
        write_extra(&with.extra, dim, &made);
    }
    Ok(ended)
}

/// The vectors made here before, by [`hash`] of their text. None when the file does not read: they
/// are made again.
fn read_extra(path: &Path, dim: usize) -> HashMap<u64, (f32, Vec<i8>)> {
    let Ok(b) = std::fs::read(path) else {
        return HashMap::new();
    };
    let Some(b) = b.strip_prefix(MAGIC) else {
        return HashMap::new();
    };
    b.chunks_exact(12 + dim)
        .filter_map(|r| {
            let (h, r) = r.split_first_chunk::<8>()?;
            let (s, r) = r.split_first_chunk::<4>()?;
            let row = r.iter().map(|&x| x as i8).collect();
            Some((u64::from_le_bytes(*h), (f32::from_le_bytes(*s), row)))
        })
        .collect()
}

/// Keeps the vectors made here. A failure costs only making them again.
fn write_extra(path: &Path, dim: usize, made: &[(u64, f32, Vec<i8>)]) {
    let mut b = Vec::with_capacity(8 + made.len() * (12 + dim));
    b.extend(MAGIC);
    for (h, scale, row) in made {
        b.extend(h.to_le_bytes());
        b.extend(scale.to_le_bytes());
        b.extend(row.iter().map(|&x| x as u8));
    }
    let new = path.with_extension("extra-new");
    if std::fs::write(&new, b).is_ok() && std::fs::rename(&new, path).is_err() {
        let _ = std::fs::remove_file(&new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_meanings_come_one_a_word_and_of_one_type() {
        let mut r = Rows {
            dim: 2,
            ids: vec![10, 11, 12, 13],
            words: vec![0, 0, 1, 2],
            // Of types 0, 1, both and none.
            kinds: vec![1, 2, 3, 0],
            scales: vec![0.0; 4],
            rows: vec![0; 8],
        };
        let q = [1.0, 0.0];
        // None has a vector yet.
        assert!(r.nearest(&q, None, 5).is_empty());
        r.set(0, &[60, 100], 1.0 / 127.0);
        r.set(1, &[127, 0], 1.0 / 127.0);
        r.set(2, &[100, 60], 1.0 / 127.0);
        // Word 0 by its nearer meaning (11), then word 1; the fourth has none.
        assert_eq!(r.nearest(&q, None, 5), [11, 12]);
        assert_eq!(r.nearest(&q, None, 1), [11]);
        assert_eq!(r.nearest(&q, Some(0), 5), [12, 10]);
        assert_eq!(r.nearest(&q, Some(1), 5), [11, 12]);
        assert!(r.nearest(&q, Some(3), 5).is_empty());
    }

    #[test]
    fn vectors_made_here_are_kept() {
        let path = std::env::temp_dir().join(format!("sozluk-extra-{}.extra", std::process::id()));
        assert!(read_extra(&path, 3).is_empty());
        write_extra(&path, 3, &[(7, 0.5, vec![1, -2, 3]), (8, 0.25, vec![0; 3])]);
        let back = read_extra(&path, 3);
        assert_eq!(back.len(), 2);
        assert_eq!(back[&7], (0.5, vec![1, -2, 3]));
        std::fs::write(&path, "broken").unwrap();
        assert!(read_extra(&path, 3).is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
