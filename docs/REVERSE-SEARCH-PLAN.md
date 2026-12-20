# Ters arama / Reverse search: plan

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
- Runs in process (ONNX runtime or candle; to decide by size and build cost on the three
  systems). The query is embedded by the model; meanings TDK added since the vectors were made
  are embedded locally as they arrive.
- Unloaded when minimised and after an idle timeout (2–5 min).

## Milestones

Step 3, hybrid reverse search:

- [x] `src/reverse.rs`: index build from `gtsy.sqlite`, FTS5 search with F5 stems and word type
      filter, vectors file reader, meaning vectors, reciprocal rank fusion; tests with real
      fixtures and written entries.
- [x] Tab "Tersine" / "Reverse" (Ctrl+4; Settings moves to Ctrl+5): the field (wired as the
      check field: `FieldInput`, edit menu, drag), the word type control, the results (a click or
      Enter opens the word), notes while the index is built or the vectors load.
- [ ] `tools/build-reverse-vectors.py`: model2vec model → `reverse-vectors.bin`, with the
      dictionary's words and stems; size report.
- [ ] Measure: index build time and size on a full `gtsy.sqlite`, query latency, memory with
      vectors. Needs the owner's PC (the cloud machine cannot reach TDK or the crawl server).
- [ ] Try the tab on screen (Xvfb on the cloud machine; the owner on Windows).
- [ ] README and TODO.

Step 4, opt-in models:

- [ ] Settings: model picker (none, static, small, large), size on disk, Remove.
- [ ] Download with SHA-256 from release assets (the updater's way), into the data folder.
- [ ] Transformer inference in process; idle timeout and unload on minimise.
- [ ] Local embedding of new meanings; vectors file per model.
- [ ] Tool to make each model's download; the owner publishes the release assets.

## Progress log

- 2026-12-20: engine and tab built and tested (278 tests pass). No vectors file exists yet, so
  only the keyword ranking has been seen working; it was not tried on a full dictionary.
