//! Offline JSONL dump for tools/history-gate.py. Uses the same parser, index and notes as the app.

use std::io::{BufWriter, Write};

use serde_json::{Value, json};

use super::*;
use std::collections::BTreeSet;

use crate::dict::{Index, Lookup, Store};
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
            missing,
        } => json!({
            "kind": match kind {
                Change::Added => "added", Change::Undecided => "undecided",
                Change::Redefined => "redefined", Change::Reworded => "reworded",
            },
            "label": label, "lo": dates.lo, "hi": dates.hi, "missing": missing,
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

/// The words `gtsy.sqlite` answers.
fn answered(path: &Path) -> BTreeSet<String> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut st = c
        .prepare("SELECT word FROM gtsy WHERE status = 'ok'")
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// The file's answer to `w`, as `Store::lookup` reads it: its JSON when it has entries.
fn source(file: &Connection, w: &str) -> Option<String> {
    let data: Vec<u8> = file
        .query_row(
            "SELECT data FROM gtsy WHERE word = ?1 AND status = 'ok'",
            [w],
            |r| r.get(0),
        )
        .ok()?;
    let json = inflate(&data)?;
    parse(&json)
        .is_some_and(|es| !es.is_empty())
        .then_some(json)
}

#[test]
#[ignore = "offline release gate; requires SOZLUK_AUDIT_HISTORY, SOZLUK_AUDIT_OUT and SOZLUK_AUDIT_GTSY"]
fn dump_history() {
    let _language = lang::hold(Lang::Tr);
    let arg = |name| PathBuf::from(std::env::var_os(name).expect(name));
    let h = History::open_path(&arg("SOZLUK_AUDIT_HISTORY")).expect("lineage archive");
    // The dictionary as the app has it: `gtsy.sqlite`.
    let gtsy = arg("SOZLUK_AUDIT_GTSY");
    let open = || Connection::open_with_flags(&gtsy, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    // A cache of live answers, as the app keeps one: the file's row is the one shown and dated,
    // and a cache row with another date must not blank it.
    let cache = Connection::open_in_memory().unwrap();
    cache
        .execute_batch(
            "CREATE TABLE gtsy(word TEXT PRIMARY KEY, status TEXT, json TEXT, fetched TEXT)",
        )
        .unwrap();
    let store = Store::from_connections(Some(open()), Some(cache));
    let file = open();
    // `replaced.sqlite` as the app has it, when its folder is given.
    let replaced =
        std::env::var_os("SOZLUK_AUDIT_DATA").and_then(|d| Replaced::open(Some(Path::new(&d))));
    let mut out = BufWriter::new(std::fs::File::create(arg("SOZLUK_AUDIT_OUT")).unwrap());
    let ix = Index::load();
    let lookup = |n: &str| match store.lookup(n) {
        Lookup::Found(es) => es,
        _ => Vec::new(),
    };
    for w in answered(&gtsy) {
        let Lookup::Found(es) = store.lookup(&w) else {
            continue;
        };
        let (from, json) = source(&file, &w).map_or(("", String::new()), |j| ("gtsy", j));
        // The answer was also seen live and cached, with today's date: the file's date stays.
        store.remember(&w, Some(&json));
        let observed = store.observed_at(&w);
        let current = Current {
            fetched: &observed,
            is_headword: &|s| ix.contains_spelling(s) || lookup(s).iter().any(|e| e.headword == s),
            sibling_names: &|n| {
                ix.exact(n)
                    .into_iter()
                    .chain(ix.variants(n))
                    .map(str::to_owned)
                    .collect()
            },
            lookup: &lookup,
        };
        // Every note, removals too: the gate reviews them before they are shown again.
        let all = all_notes(Some(&h), replaced.as_ref(), &w, &es, &current, true);
        let visible = visible_notes(all.clone(), SHOW_REMOVALS);
        let entries: Vec<_> = es
            .iter()
            .map(|e| {
                json!([
                    e.headword,
                    e.meanings.iter().map(|m| &m.text).collect::<Vec<_>>(),
                ])
            })
            .collect();
        store.remember(&w, None);
        let row = json!({"word": w, "source": from, "fetched": observed, "observed": observed, "entries": entries,
            "notes": all.iter().map(note).collect::<Vec<_>>(),
            "visible": visible.iter().map(note).collect::<Vec<_>>(),
        });
        serde_json::to_writer(&mut out, &row).unwrap();
        writeln!(out).unwrap();
    }
    out.flush().unwrap();
}
