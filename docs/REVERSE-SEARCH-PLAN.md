# Anlamdan / Reverse search: plan

The owner's idea (2026-12-20): a tab to find a word one cannot bring to mind, from a description
of its meaning ("açık yerde duyulan korku" → `agorafobi`). This file is the plan and the record of
progress; it is updated with each commit on the branch `claude/sozluk-reverse-search`.

## Decisions (the owner's)

- **Hybrid** ("Queue hybrid"): keyword search (SQLite FTS5) and static embeddings, the two
  rankings merged.
- **Models are opt-in downloads** ("Add it"): nothing is added to the installer. Only FTS5 is
  built in. The static model and two transformer models (a small and a large one) are each one
  download of model plus precomputed meaning vectors, checked by SHA-256, hosted as GitHub
  release assets like the updates. Settings shows a picker, the size on disk and a Remove button.
  New or changed TDK meanings get vectors embedded locally as they arrive.
- **Runtime** (2026-12-20): ONNX Runtime, downloaded with each transformer model (10–20 MB more per
  model), not candle built in: the installer grows by about 2 MB only.
- **Unloading**: the model is unloaded when the window is minimised and after a short idle
  timeout. Reverse search is not used from the lookup shortcut, so a reload after it is fine.
- Order: toolkit move → gtsy work (PR #44) → hybrid reverse search (this branch) → opt-in model
  downloads. No merge and no release without the owner's word.

## Design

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
  fiil, zarf, özel isim).

### Meaning ranking (opt-in file)

- `reverse-vectors.bin` in the data folder: static word vectors for every word form of the
  dictionary's meanings and for every five-letter stem (`~stem`), int8 with a scale per row
  (format in `src/reverse.rs`, `Vectors`). Made by `tools/build-reverse-vectors.py` from a
  model2vec model distilled from a multilingual sentence model.
- A text's vector is the mean of its words' (a word not in the file is found by its stem); the
  meaning vectors are made when the file is loaded (a mean of word vectors is cheap), so a new
  dictionary needs no new vectors file. Brute-force dot product over all meanings.
- Merged with the keyword ranking by reciprocal rank fusion (k = 60).
- Dropped when the window is hidden (with the other memory the app gives back), loaded again at
  the next search.

### Transformer models (step 4)

- A small (multilingual-e5-small int8, about 120 MB) and a large one (e5-base or bge-m3 class),
  each one download: the model and its meaning vectors, made by a tool on the owner's PC.
- Runs in process on ONNX Runtime, a library downloaded with the model and loaded at run time. The query is embedded by the model; meanings TDK added since the vectors were made
  are embedded locally as they arrive.
- Unloaded when minimised and after an idle timeout (2–5 min).

## Milestones

Step 3, hybrid reverse search:

- [x] `src/reverse.rs`: index build from `gtsy.sqlite`, FTS5 search with F5 stems and word type
      filter, vectors file reader, meaning vectors, reciprocal rank fusion; tests with real
      fixtures and written entries.
- [x] Tab "Anlamdan" / "By meaning" (Ctrl+4; first called "Tersine" / "Reverse"; Settings moves to Ctrl+5): the field (wired as the
      check field: `FieldInput`, edit menu, drag), the word type control, the results (a click or
      Enter opens the word), notes while the index is built or the vectors load.
- [x] `tools/build-reverse-vectors.py`: model2vec model → `reverse-vectors.bin`, with the
      dictionary's words and stems; size report. Tried with `--fake-dim` only (hashed vectors):
      the cloud machine cannot download a model.
- [x] Measure on a synthetic dictionary of 97,000 words and 161,452 meanings (random words of
      the headword list; real meanings may differ): index built in 3.5 s, 34 MB on disk; a
      keyword search 7 ms; vectors file 12 MB at 128 numbers a word (23 MB at 256) for 67,000
      forms and 21,000 stems; meaning vectors made in 0.7 s, 30 MB held; both rankings 16–20 ms.
      (`cargo test --release bench_reverse -- --ignored --nocapture` with `SOZLUK_BENCH_GTSY`
      and `SOZLUK_BENCH_VECTORS`.)
- [ ] Measure on the real dictionary and a real model (the owner's PC), and tune
      `MIN_SIMILARITY` (0.3, untuned) and the stopwords.
- [x] Tried on screen under Xvfb with a sample dictionary (keyword results; hashed vectors
      loaded).
- [x] README.

Step 4, opt-in models:

- [ ] Settings: model picker (none, static, small, large), size on disk, Remove.
- [ ] Download with SHA-256 from release assets (the updater's way), into the data folder.
- [ ] Transformer inference in process; idle timeout and unload on minimise.
- [ ] Local embedding of new meanings; vectors file per model.
- [ ] Tool to make each model's download; the owner publishes the release assets.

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
- bge-m3 is twice the size of e5-base and not better here. An int8 e5-base is not tried yet.
- Meaning vectors kept as signed bytes lose little. Putting the headword or the names that point to
  it before the meaning does not help.
- `agorafobi` has no meaning of its own in TDK's data: it points to `alan korkusu`, so it can never
  be a result (12,478 headwords are pointed to like this). Show such names beside the result.

## Progress log

- 2026-12-20: engine and tab built and tested; tab seen on screen; measured on a synthetic full
  dictionary. No real vectors file yet: the meaning ranking's quality is unknown.
