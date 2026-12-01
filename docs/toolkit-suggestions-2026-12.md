# Toolkit suggestions, 2026-12

New pieces merged in markdown-shared-rs (main 79e7fb9): `propgrid` (#135), `controls::number::NumberField` (#136), `datepicker` (#137), the `taskbar` count badge and `mdshared_ui::Image` (#134). `combo` (#139) is not merged yet and is left out. Read `docs/features/*.md` and the CATALOGUE row in the toolkit before adopting. Each item below needs a toolkit pin at or after 79e7fb9.

| Where | Piece | What it replaces or fills | Effort |
|---|---|---|---|
| `src/draw/other.rs:887-901` (the `line` closure in the offline-data card) | `propgrid` with `Overflow::Ellipsis` | Labels and right-aligned values measured and elided by hand; the grid measures the label column and lets values be selected and copied. Check that its left-aligned values suit the card before switching. | S |
| `src/app.rs:1760` | `mdshared_ui::Image` | The icon is built as `mdshared_text::image::Image`; the re-export is the same type. `mdshared-text` stays a dependency for `Bitmap` and `encode_png` (`src/draw.rs:9`, `:3405`). | S |

## 2026-12-01 (second survey)

Pieces merged in markdown-shared-rs on 2026-12-01 (toolkit main f70174e): `settings::Form::inline` and its row kinds (#145, #154), `InfoBar` actions (#143, #161), menu rows (#141). Read `docs/features/*.md` and the CATALOGUE rows before adopting. The app pins `mdshared-*` at c323535 (2026-11-29, in `Cargo.toml` and `Cargo.lock`), which is older than all of them, so each item needs a pin bump to f70174e (or a later main). The toolkit kept these changes opt-in, so a bump should be source compatible, but it was not built here. The app does not match on `settings::Row` or `menu::Item` fields in a way found by search, but check at the bump.

| Where | Piece | What it replaces or fills | Effort |
|---|---|---|---|
| `src/draw.rs:2440-2540` (Appearance card: theme and language rows), `:2798-2970` (`switch_row`, `draw_switches`), `src/draw/other.rs:827` (`settings`) | `settings::Form::inline` with segmented and switch rows (#145, #154) | The settings page is drawn by hand: card, labels, `w::segmented_text`, `w::toggle` and a hit rectangle per row, with fixed y offsets. The inline form gives grouped cards, row spacing, focus keys and the segmented control. The saved-names list and the update buttons may stay hand-drawn below or beside the form. | L |
| `src/draw.rs:1402-1431` (the "also written apart" bar and the old-spelling bar, each with an "Aç" text drawn in a rect beside `w::infobar`) | `InfoBar::new(..)` with `action_with(id, "Aç", ActionKind::Subtle)` (#143) | `w::infobar` (`src/widgets.rs:213`) draws the card, and the "Aç" link is a separate 48 px rect with its own hit; an InfoBar action is part of the bar, wraps with the text and has hover, press and focus states. | S |
| `src/draw.rs:1333`, `:1353`, `:2540` (warning bars with no action) | `InfoBar` with `Severity::Warning` | `w::infobar` (`src/widgets.rs:213`) is a hand-built copy: tinted frame, glyph and paragraph, with the colours from `g.c.warn_card` and `warn_line`. The toolkit bar has the severity colours (high contrast too) and `stack_layout`. Do this together with the previous item so the app has one bar. | S |
| `src/app/other.rs:529-533` (the "Tek sözlük" row, built as `Item::new(..).sep().enabled(false)`) | `Item::heading()` through `Menu::new_marked` (#141) | A disabled row stands in for a group heading in the scope menu; `heading` has its own height, muted 11 px semibold text, and is skipped by the keyboard. The hint rows at `:534-555` stay plain disabled rows. | S |
