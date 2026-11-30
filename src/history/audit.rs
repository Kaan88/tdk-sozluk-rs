//! Offline JSONL dump for tools/history-gate.py. Uses the same parser, index and notes as the app.

use std::io::{BufWriter, Write};

use serde_json::{Value, json};

use super::*;
use crate::dict::Index;
use crate::lang::{self, Lang};

fn note(n: &Note) -> Value {
    let mut row = match &n.0 {
        NoteKind::Spelling {
            old,
            new,
            edition,
            dates,
        } => json!({
            "kind": "spelling", "old": old, "new": new, "edition": edition, "lo": dates.lo, "hi": dates.hi,
        }),
        NoteKind::Meaning {
            kind,
            label,
            senses,
            dates,
        } => json!({
            "kind": match kind { Change::Added => "added", Change::Undecided => "undecided", Change::Reworded => "reworded" },
            "label": label, "lo": dates.lo, "hi": dates.hi,
            "senses": senses.iter().map(|s| json!({"entry": s.entry, "number": s.number, "old": s.old})).collect::<Vec<_>>(),
        }),
        NoteKind::Removed {
            text,
            edition,
            dates,
        } => json!({
            "kind": "removed", "old": text, "edition": edition, "lo": dates.lo, "hi": dates.hi,
        }),
        NoteKind::More(n) => json!({ "kind": "more", "n": n }),
    };
    row["tr"] = json!(n.text());
    row["old_rows"] = json!(n.old_rows());
    lang::set(Lang::En);
    row["en"] = json!(n.text());
    lang::set(Lang::Tr);
    row
}

fn read(c: &Connection, w: &str) -> Vec<Entry> {
    let mut st = c
        .prepare_cached("SELECT data FROM gts WHERE word = ?1 AND status = 'ok'")
        .unwrap();
    let mut es = st
        .query_row([w], |r| r.get::<_, Vec<u8>>(0))
        .ok()
        .and_then(|b| parse(&inflate(&b)?))
        .unwrap_or_default();
    keep_asked(&mut es, w);
    es
}

#[test]
#[ignore = "offline release gate; requires SOZLUK_AUDIT_GTS, SOZLUK_AUDIT_HISTORY and SOZLUK_AUDIT_OUT"]
fn dump_history() {
    let _language = lang::hold(Lang::Tr);
    let arg = |name| PathBuf::from(std::env::var_os(name).expect(name));
    let h = History::open_path(&arg("SOZLUK_AUDIT_HISTORY")).expect("lineage archive");
    let c = Connection::open_with_flags(arg("SOZLUK_AUDIT_GTS"), OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap();
    let mut out = BufWriter::new(std::fs::File::create(arg("SOZLUK_AUDIT_OUT")).unwrap());
    let ix = Index::load();
    let mut st = c
        .prepare("SELECT word, data, fetched FROM gts WHERE status = 'ok' ORDER BY word")
        .unwrap();
    let mut rows = st.query([]).unwrap();
    while let Some(r) = rows.next().unwrap() {
        let (w, data, fetched): (String, Vec<u8>, String) =
            (r.get(0).unwrap(), r.get(1).unwrap(), r.get(2).unwrap());
        let mut es =
            parse(&inflate(&data).expect("current compressed JSON")).expect("current entry array");
        keep_asked(&mut es, &w);
        let current = Current {
            fetched: &fetched,
            is_headword: &|s| {
                ix.contains_spelling(s) || read(&c, s).iter().any(|e| e.headword == s)
            },
            sibling_names: &|n| {
                ix.exact(n)
                    .into_iter()
                    .chain(ix.variants(n))
                    .map(str::to_owned)
                    .collect()
            },
            lookup: &|s| read(&c, s),
        };
        let all = all_notes(Some(&h), None, &w, &es, &current);
        let mut visible = all.clone();
        fit_notes(&mut visible);
        let entries: Vec<_> = es
            .iter()
            .map(|e| {
                json!([
                    e.headword,
                    e.meanings.iter().map(|m| &m.text).collect::<Vec<_>>(),
                ])
            })
            .collect();
        let row = json!({"word": w, "fetched": fetched, "entries": entries,
            "notes": all.iter().map(note).collect::<Vec<_>>(),
            "visible": visible.iter().map(note).collect::<Vec<_>>(),
        });
        serde_json::to_writer(&mut out, &row).unwrap();
        writeln!(out).unwrap();
    }
    out.flush().unwrap();
}
