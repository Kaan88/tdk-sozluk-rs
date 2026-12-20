# Anlamdan / Reverse search: plan

The owner's idea (2026-12-20): a tab to find a word one cannot bring to mind, from a description
of its meaning ("açık yerde duyulan korku" → `agorafobi`). This file is the design and what was
measured. First released in 0.13.1.

## Decisions (the owner's)

- **Models are opt-in downloads** ("Add it"): nothing is added to the installer. Only the keyword
  search (SQLite FTS5) is built in. Settings shows the model, its size and a Delete button.
  New or changed TDK meanings get vectors embedded locally as they arrive.
- **One model, the medium one, compressed.** There were two to choose from at first; the owner tried
  both and dropped the small one (2026-12-20): it finds less, and saves 57 MB of download and little
  time. What cannot run the one cannot run the other either. No large one and no static word vectors
  (first planned as a hybrid of keywords and static vectors; the measurements below ended that).
  With a model its ranking is used alone; keywords are for a copy without one.
- **Pointer words** are shown beside the word they point to (`agorafobi` beside `alan korkusu`).
- **Runtime**: ONNX Runtime, downloaded with the model, not candle built in.
- **Unloading**: the model is unloaded when the window is out of sight and after a short idle
  time. Reverse search is not used from the lookup shortcut, so a reload after it is fine.

## Design

### The box

- The box at the top of the window is the description's on this tab and the search's on the others,
  each with its own text: a second field on the page threw the owner off (2026-12-20). A description
  of more than one word typed in the search and not opened goes along to the tab.

### Keyword ranking (built in)

- `reverse.sqlite` in the data folder, built by the app from the installed `gtsy.sqlite` on a
  worker the first time the tab is opened, and again whenever the dictionary file changes
  (`reverse::source_key`: size and time). A stale index keeps answering while the new one is
  built as `reverse.sqlite.new`, then put in place.
- One row per meaning with text of its own (`docs`: word, word type, meaning, example); a meaning
  that only points to another word is left out. FTS5 table, contentless, two columns: the
  meaning and the example (BM25 weights 1 and 0.25).
- Turkish stemming: each word folded (`ç`→`c`, `ı`→`i`, …) and cut to its first five letters
  (F5 stemming; Can et al. 2008 found it as good as a full Turkish stemmer for retrieval). A
  query word shorter than five letters matches as a prefix. A short stopword list.
- Results are words, each with the meaning that fits best; a word type filter (isim, sıfat,
  fiil, zarf, özel isim). TDK never writes "fiil": a verb's label is the cases it takes (`-i`,
  `nesnesiz`), and phrases have no label, so one that ends in -mak/-mek with a meaning that does
  too counts as a verb (`reverse::kinds_of`).
- A build that fails is tried again when the tab is opened, or by typing after a minute. A new
  dictionary waits for a build that reads the old one.

### Meaning ranking (opt-in download)

- `tools/build-reverse-model.py` makes the files of the GitHub pre-release `anlamdan-1` (never the
  latest release: self-update reads that one): the `.onnx` and the `.pack`, and ONNX Runtime
  for each system. `src/reverse/files_table.rs` holds their sizes and SHA-256.
- **Model**: multilingual-e5-base with only the word pieces Turkish text needs (about
  31,500 of 250,000) and weights as signed bytes.
- **Pack** (`Pack` in `src/reverse/model.rs`): the word pieces, a projection of the model's vectors
  to 256 numbers, and the vector of every meaning by the hash of its text. The app splits text
  itself (`Pieces`); on all 106,700 meaning texts it does so as the model's own tokenizer does.
- **Worker** (`src/reverse/worker.rs`): one thread holds the model. It gives each meaning of the
  index its vector from the pack, else from an earlier run (`.extra`), else from the model, a few at
  a time between searches. A search is a dot product over all meanings. It ends after three minutes
  without a search and when the window goes out of sight. Loaded, it takes 245 to 290 MB of memory
  (two Linux machines, 2026-12-20).
- The library is checked against its SHA-256 before each load. On Windows the Visual C++ runtime's
  version is looked at first: ONNX Runtime ends the process with one older than 14.40. On a Mac the
  library needs macOS 14. Both are looked at before a download too.
- The files are in `anlamdan` in the data folder; another version's are deleted when a download is
  done and at start.

## Milestones

- [x] `src/reverse.rs`: index build from `gtsy.sqlite`, FTS5 search with F5 stems and word type
      filter; tests with real fixtures and written entries.
- [x] Tab "Anlamdan" / "By meaning" (Ctrl+4; Settings moves to Ctrl+5): the field, the word type
      control, the results, notes while the index is built.
- [x] Measured on the real dictionary and real models.
- [x] The tool that makes the downloads; both models and the runtime made.
- [x] Download with SHA-256, Settings card, Delete.
- [x] Inference in process, idle end and unload out of sight, local vectors for new meanings.
- [x] The pre-release `anlamdan-1` is published (2026-12-20, with the owner's word). The download
      and both models are tried on GitHub's Windows, Linux and macOS runners: 32 and 36 of 55 on each,
      25 to 40 ms a search there.
- [x] Tried by the owner on a Windows PC (2026-12-20): better with vague descriptions than small.
- [ ] Tried by a person on Linux or a Mac.

## Measured on the real dictionary (2026-12-20)

112,364 meanings (`gtsy.sqlite` of 2026-12-18), 55 descriptions in everyday words with the headwords
that answer them; a Python port of the ranking, not the app itself. How many have an answer in
the first 5 and 10 results:

| Ranking | Top 5 | Top 10 | Model file |
|---|---|---|---|
| Keywords | 16 | 20 | none |
| Keywords + static vectors (this branch) | 19 | 24 | 28 MB |
| multilingual-e5-small, int8 | 23 | 30 | 113 MB |
| multilingual-e5-small | 26 | 31 | 448 MB |
| multilingual-e5-base | 35 | 37 | 1,058 MB |
| bge-m3 | 27 | 34 | 2,162 MB |

- The equal-weight merge with the keywords takes a transformer's gain away (first 30
  descriptions, top 10: e5-small 18 → 12, e5-base 21 → 11). Keywords at 0.15 to 0.3 of the weight
  do not help either. With a transformer, use its ranking alone.
- bge-m3 is twice the size of e5-base and not better here.
- Putting the headword or the names that point to it before the meaning does not help.
- `agorafobi` has no meaning of its own in TDK's data: it points to `alan korkusu`, so it can never
  be a result (12,478 headwords are pointed to like this). Such names are shown beside the result.

As published, of which only medium is used (word pieces cut, signed bytes per channel, vectors of 256 numbers as signed bytes):

| Model | Top 5 | Top 10 | Model file | All of it, gzip'd, on Windows |
|---|---|---|---|---|
| small | 29 | 32 | 33 MB | 53 MB |
| medium | 31 | 36 | 106 MB | 110 MB |

The descriptions and their answers are in `tests/fixtures/anlamdan.tsv`; the ignored test `bench_reverse` runs them in the
app's own code. They also chose the models and their settings, so expect somewhat less of others.
