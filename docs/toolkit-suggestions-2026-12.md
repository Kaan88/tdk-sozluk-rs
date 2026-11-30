# Toolkit suggestions, 2026-12

New pieces merged in markdown-shared-rs (main 79e7fb9): `propgrid` (#135), `controls::number::NumberField` (#136), `datepicker` (#137), the `taskbar` count badge and `mdshared_ui::Image` (#134). `combo` (#139) is not merged yet and is left out. Read `docs/features/*.md` and the CATALOGUE row in the toolkit before adopting. Each item below needs a toolkit pin at or after 79e7fb9.

| Where | Piece | What it replaces or fills | Effort |
|---|---|---|---|
| `src/draw/other.rs:887-901` (the `line` closure in the offline-data card) | `propgrid` with `Overflow::Ellipsis` | Labels and right-aligned values measured and elided by hand; the grid measures the label column and lets values be selected and copied. Check that its left-aligned values suit the card before switching. | S |
| `src/app.rs:1760` | `mdshared_ui::Image` | The icon is built as `mdshared_text::image::Image`; the re-export is the same type. `mdshared-text` stays a dependency for `Bitmap` and `encode_png` (`src/draw.rs:9`, `:3405`). | S |
