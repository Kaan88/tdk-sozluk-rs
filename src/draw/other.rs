//! The settings card, scope control and the three specialised result layouts.

use mdshared_ui::check::{Tick, draw_tick};
use mdshared_ui::gfx::Wrap;
use mdshared_ui::link::{self, Link};
use mdshared_ui::slider;

use super::*;
use crate::app::other::{Row, State};
use crate::download::OzelEvent;
use crate::ozel::{self, Dict, Group, Scope};

pub(super) fn scope_field(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, field: Rect) -> f32 {
    let pal = g.c.pal;
    let scope = s.scope();
    let text = scope.name();
    let width = (p.measure(Face::Ui, 12.5, text).ceil() + 32.0).min(field.w * 0.53);
    let r = Rect::new(
        field.right() - width - 5.0,
        field.y + 4.0,
        width,
        field.h - 8.0,
    );
    p.fill(Rect::new(r.x - 4.0, r.cy() - 9.0, 1.0, 18.0), pal.line);
    if scope != Scope::All {
        p.rbox(r, 5.0, pal.on);
    }
    let menu = if scope == Scope::All {
        r
    } else {
        Rect::new(r.x, r.y, r.w - 23.0, r.h)
    };
    g.row(p, menu, Hit::ScopeMenu);
    p.text(
        Face::Ui,
        12.5,
        r.x + 8.0,
        r.cy(),
        text,
        if scope == Scope::All {
            pal.muted
        } else {
            pal.text
        },
        r.w - 29.0,
    );
    if scope == Scope::All {
        p.icon(glyph::DOWN, 11.0, r.right() - 12.0, r.cy(), pal.muted);
    } else {
        let clear = Rect::new(menu.right(), r.y, 23.0, r.h);
        g.row(p, clear, Hit::ScopeClear);
        p.icon(glyph::CLOSE, 11.0, clear.cx(), clear.cy(), pal.muted);
    }
    s.other.anchor = field;
    width + 10.0
}

pub(super) fn suggestions(s: &Sozluk, g: &mut Pg<'_>, p: &mut Painter, field: Rect) {
    let pal = g.c.pal;
    let start = s.other.suggestion_start;
    let rows = s.results.len().saturating_sub(start).min(5);
    let scope = s.scope();
    let footer = match scope {
        Scope::One(Dict::Ads) => Some(tf!(
            "Atasözleri ve Deyimler'de {} sonuç · Enter: tümünü listele",
            "{} matches in Proverbs and Idioms · Enter: list all",
            fmt_n(s.other.suggestion_count as u64)
        )),
        Scope::One(d) => Some(tf!(
            "{} · {} sonuç · Enter: tümünü listele",
            "{} · {} matches · Enter: list all",
            d.menu_name(),
            fmt_n(s.other.suggestion_count as u64)
        )),
        Scope::Other => Some(tf!(
            "{} sonuç · Enter: tümünü listele",
            "{} matches · Enter: list all",
            fmt_n(s.other.suggestion_count as u64)
        )),
        Scope::All if rows == 0 => Some(tl("Enter: TDK'ye sor", "Enter: ask TDK").into()),
        Scope::Gts if rows == 0 => {
            Some(tl("Böyle başlayan madde yok.", "No headword starts so.").into())
        }
        _ => None,
    };
    let r = Rect::new(
        field.x,
        field.bottom() + 4.0,
        field.w,
        12.0 + 28.0 * rows as f32 + if footer.is_some() { 26.0 } else { 0.0 },
    );
    p.soft_shadow(r, 8.0, &mdshared_ui::gfx::Shade::POPUP, 0.33);
    p.frame(r, 8.0, pal.popup, pal.popup_line);
    g.hit(r, Hit::Suggestions);
    for i in start..start + rows {
        let rr = Rect::new(
            r.x + 6.0,
            r.y + 6.0 + 28.0 * (i - start) as f32,
            r.w - 12.0,
            28.0,
        );
        let hit = Hit::Result(i);
        if i == s.sel {
            p.rbox(rr, 5.0, pal.hover);
            g.hit(rr, hit);
        } else {
            g.row(p, rr, hit);
        }
        let preview = s.other.previews.get(i).and_then(Option::as_deref);
        let room = if preview.is_some() {
            rr.w * 0.55
        } else {
            rr.w - 16.0
        };
        let width = p.text(
            Face::Semibold,
            13.0,
            rr.x + 8.0,
            rr.cy(),
            &s.results[i],
            pal.text,
            room,
        );
        if let Some(text) = preview {
            let x = rr.x + 18.0 + width.min(room);
            p.text(
                Face::Ui,
                12.5,
                x,
                rr.cy(),
                text,
                pal.muted,
                rr.right() - x - 8.0,
            );
        }
    }
    if let Some(text) = footer {
        let y = r.bottom() - 29.0;
        if rows > 0 {
            rule(p, pal.line, r.x + 6.0, y, r.w - 12.0);
        }
        p.text(
            Face::Ui,
            11.5,
            r.x + 14.0,
            r.bottom() - 15.0,
            &text,
            pal.muted,
            r.w - 28.0,
        );
    }
}

fn rule(p: &mut Painter, ink: [u8; 3], x: f32, y: f32, width: f32) {
    p.fill(Rect::new(x, y, width, 1.0), ink);
}

fn action(g: &mut Pg<'_>, p: &mut Painter, x: f32, y: f32, width: f32, text: &str, hit: Hit) {
    let r = Rect::new(x, y, Link::new(text).measure(p).min(width), 22.0);
    link::draw_link(
        p,
        &g.c.pal,
        r,
        text,
        link::Look {
            hovered: g.hovered(&hit),
            pressed: g.pressed(&hit),
            ..Default::default()
        },
    );
    g.hit(r, hit);
}

fn history_label() -> &'static str {
    tl("Eski TDK verisi", "Historical TDK data")
}

fn source(s: &Sozluk, pending: bool) -> String {
    if pending {
        return tl("TDK’ye soruluyor", "Asking TDK").into();
    }
    let from_snapshot = s
        .other
        .installed
        .as_ref()
        .map(|m| m.written.as_str())
        .filter(|s| !s.is_empty());
    let from_row = s
        .other
        .rows
        .iter()
        .filter_map(|r| match &r.state {
            State::Found(a) if !a.historical && !a.records.is_empty() && !a.fetched.is_empty() => {
                Some(a.fetched.as_str())
            }
            _ => None,
        })
        .max();
    match from_snapshot.or(from_row) {
        Some(date) => format!(
            "ozel.sozluk.gov.tr · {}",
            date.split_whitespace().next().unwrap_or(date)
        ),
        None => "ozel.sozluk.gov.tr".into(),
    }
}

/// Whether a live lookup is under way, and what to say of one that failed (TDK's limit first,
/// then an answer that did not read, then the network).
fn flags(rows: &[Row]) -> (bool, Option<String>) {
    let failure = |rank: fn(&ozel::LiveError) -> bool| {
        rows.iter().find_map(|r| match &r.state {
            State::Failed(e) if rank(e) => Some(e.clone()),
            _ => None,
        })
    };
    let failed = failure(|e| *e == ozel::LiveError::Blocked)
        .or_else(|| failure(|e| matches!(e, ozel::LiveError::Answer(_))))
        .or_else(|| failure(|_| true));
    (
        rows.iter().any(|r| matches!(r.state, State::Pending)),
        failed.map(|e| failure_text(&e)),
    )
}

/// A failed live lookup, for the reader.
fn failure_text(e: &ozel::LiveError) -> String {
    match e {
        ozel::LiveError::Blocked => tl(
            "TDK bir süre beklemeyi istedi; birazdan yeniden deneyin.",
            "TDK asked us to wait; try again shortly.",
        )
        .to_string(),
        ozel::LiveError::Unreachable(_) => tl(
            "TDK'ye şu an ulaşılamıyor.",
            "TDK cannot be reached right now.",
        )
        .to_string(),
        ozel::LiveError::Answer(why) => tf!(
            "TDK'nin yanıtı okunamadı ({}).",
            "TDK's answer could not be read ({}).",
            why
        ),
    }
}

fn pending_hint() -> (&'static str, &'static str) {
    (
        tl(
            "Gelen yanıt bu bilgisayarda saklanır. TDK yanıt vermezse:",
            "The answer is stored on this computer. If TDK does not respond:",
        ),
        tl("ozel.sozluk.gov.tr'de aç", "Open on ozel.sozluk.gov.tr"),
    )
}

fn pending_inline(p: &mut Painter, width: f32) -> Option<f32> {
    let (hint, site) = pending_hint();
    let x = p.measure(Face::Ui, 12.5, hint) + 5.0;
    (x + Link::new(site).measure(p) <= width).then_some(x)
}

fn live_status(
    g: &mut Pg<'_>,
    p: &mut Painter,
    r: Rect,
    pending: bool,
    failed: Option<&str>,
) -> f32 {
    let pal = g.c.pal;
    let mut y = r.y + 8.0;
    let (hint, site) = pending_hint();
    if pending {
        if g.screen_rect(r).y + 62.0 > g.clip.y && g.screen_rect(r).y < g.clip.bottom() {
            slider::draw_spinner(p, &pal, g.anim, "ozel-live", r.x + 7.0, y + 8.0, 6.0);
        }
        y += p.paragraph(
            Face::Ui,
            12.5,
            r.x + 22.0,
            y,
            (r.w - 22.0).max(1.0),
            tl(
                "Bu söz önbellekte henüz yok, TDK'ye soruluyor… (en çok 30 sn)",
                "This word is not cached yet. Asking TDK… (up to 30 s)",
            ),
            pal.muted,
        ) + 5.0;
        if failed.is_none()
            && let Some(x) = pending_inline(p, r.w)
        {
            p.text(Face::Ui, 12.5, r.x, y + 11.0, hint, pal.muted, x);
            action(g, p, r.x + x, y, r.w - x, site, Hit::OzelSite);
            return y + 30.0 - r.y;
        }
        y += p.paragraph(Face::Ui, 12.5, r.x, y, r.w, hint, pal.muted) + 2.0;
    }
    if let Some(failed) = failed {
        y += p.paragraph(Face::Ui, 12.5, r.x, y, r.w, failed, pal.muted) + 4.0;
    }
    action(g, p, r.x, y, r.w, site, Hit::OzelSite);
    y + 30.0 - r.y
}

fn live_height(p: &mut Painter, width: f32, pending: bool, failed: Option<&str>) -> f32 {
    let mut h = 38.0;
    if pending {
        h += p.paragraph_height(
            Face::Ui,
            12.5,
            (width - 22.0).max(1.0),
            tl(
                "Bu söz önbellekte henüz yok, TDK'ye soruluyor… (en çok 30 sn)",
                "This word is not cached yet. Asking TDK… (up to 30 s)",
            ),
        ) + 5.0;
        if failed.is_none() && pending_inline(p, width).is_some() {
            return h;
        }
        h += p.paragraph_height(Face::Ui, 12.5, width, pending_hint().0) + 2.0;
    }
    if let Some(failed) = failed {
        h += p.paragraph_height(Face::Ui, 12.5, width, failed) + 4.0;
    }
    h
}

pub(super) fn card(s: &Sozluk, g: &mut Pg<'_>, p: &mut Painter, mut r: Rect) -> f32 {
    if s.current.is_none() || s.other.shown_in != Scope::All || r.w < 120.0 {
        return 0.0;
    }
    let (pending, failed) = flags(&s.other.rows);
    let rows: Vec<_> = s.other.rows.iter().filter(|r| r.count() > 0).collect();
    let failed = failed.as_deref();
    if rows.is_empty() && !pending && failed.is_none() {
        return 0.0;
    }
    let pal = g.c.pal;
    r.y += 20.0;
    r.h = 40.0;
    for row in &rows {
        r.h += 38.0
            + body(
                None,
                p,
                Rect::new(r.x + 34.0, 0.0, r.w - 48.0, 0.0),
                row,
                Style::Card,
            );
    }
    if pending || failed.is_some() {
        r.h += live_height(p, r.w - 28.0, pending, failed);
    }
    p.frame(r, 8.0, pal.popup, pal.line);
    let source = source(s, pending);
    let title_width = p.measure(Face::Semibold, 13.5, ozel::title());
    let source_width = p.measure(Face::Ui, 11.5, &source);
    p.text(
        Face::Semibold,
        13.5,
        r.x + 14.0,
        r.y + 20.0,
        ozel::title(),
        pal.text,
        r.w - 28.0,
    );
    if title_width + source_width + 42.0 <= r.w {
        p.text_right(
            Face::Ui,
            11.5,
            r.right() - 14.0,
            r.y + 20.0,
            &source,
            pal.faint,
        );
    }
    let mut y = r.y + 40.0;
    for row in rows {
        rule(p, pal.line, r.x + 1.0, y, r.w - 2.0);
        heading(
            g,
            p,
            Rect::new(r.x + 5.0, y + 1.0, r.w - 10.0, 36.0),
            row,
            false,
        );
        y += 38.0;
        y += body(
            Some(g),
            p,
            Rect::new(r.x + 34.0, y, r.w - 48.0, 0.0),
            row,
            Style::Card,
        );
    }
    if pending || failed.is_some() {
        rule(p, pal.line, r.x + 1.0, y, r.w - 2.0);
        live_status(
            g,
            p,
            Rect::new(r.x + 14.0, y, r.w - 28.0, 0.0),
            pending,
            failed,
        );
    }
    r.h + 20.0
}

fn heading(g: &mut Pg<'_>, p: &mut Painter, r: Rect, row: &Row, plain: bool) {
    let pal = g.c.pal;
    g.row(p, r, Hit::OzelRow(row.dict));
    g.rows_y.push((row.dict, r.y));
    glyph::draw_disclosure_animated(
        p,
        g.anim,
        ("ozel-row", row.dict),
        r.x + 13.0,
        r.cy(),
        13.0,
        row.open,
        pal.faint,
    );
    let count = fmt_n(row.count() as u64);
    let count_w = p.measure(Face::Ui, 12.0, &count);
    p.text_right(Face::Ui, 12.0, r.right() - 9.0, r.cy(), &count, pal.muted);
    let short = row.dict.short();
    let tag_w = p.measure(Face::Ui, 11.0, short) + 10.0;
    let face = if plain { Face::Semibold } else { Face::Ui };
    let x = r.x + 29.0;
    let max = (r.right() - x - tag_w - count_w - 24.0).max(1.0);
    let text_w = p
        .text(face, 13.5, x, r.cy(), row.dict.name(), pal.text, max)
        .min(max);
    let tag = Rect::new(x + text_w + 8.0, r.cy() - 8.0, tag_w, 16.0);
    p.frame(tag, 4.0, if plain { pal.page } else { pal.popup }, pal.line);
    p.text_center(Face::Ui, 11.0, tag, short, pal.muted);
    if plain {
        rule(p, pal.line, r.x, r.bottom(), r.w);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Card,
    Other,
    Single,
}

fn body(mut g: Option<&mut Pg<'_>>, p: &mut Painter, r: Rect, row: &Row, style: Style) -> f32 {
    if !row.open || row.count() == 0 {
        return 0.0;
    }
    let Some(entries) = &row.display else {
        return 0.0;
    };
    let mut y = r.y + 4.0;
    if matches!(&row.state, State::Found(a) if a.historical) {
        if let Some(g) = g.as_deref_mut() {
            p.text(
                Face::Semibold,
                11.5,
                r.x,
                y + 8.0,
                history_label(),
                g.c.pal.warn,
                r.w,
            );
        }
        y += 23.0;
    }
    let limit = if row.more {
        usize::MAX
    } else {
        match style {
            Style::Card => 5,
            Style::Other => 3,
            Style::Single => 11,
        }
    };
    let mut remaining = limit;
    if style == Style::Single {
        let groups: &[Group] = match row.dict {
            Dict::Ads => &[Group::Proverb, Group::Idiom, Group::Other],
            Dict::Kisi => &[Group::Male, Group::Female, Group::Both, Group::Other],
            _ => &[Group::Other],
        };
        let mut first = true;
        for &group in groups {
            let members = entries.iter().filter(|e| e.group == group);
            let n = members.clone().count();
            if n == 0 || remaining == 0 {
                continue;
            }
            if !group.name().is_empty() {
                if let Some(g) = g.as_deref_mut() {
                    p.text(
                        Face::Semibold,
                        12.5,
                        r.x,
                        y + 10.0,
                        &format!("{}  {}", group.name(), fmt_n(n as u64)),
                        g.c.pal.muted,
                        r.w,
                    );
                }
                y += 26.0;
            }
            for (i, entry) in members.take(remaining).enumerate() {
                let area = Rect::new(r.x, y, r.w, 0.0);
                y += entry_block(
                    g.as_deref_mut(),
                    p,
                    area,
                    entry,
                    Some((i + 1, first)),
                    false,
                );
                remaining -= 1;
                first = false;
            }
        }
    } else {
        for (i, entry) in entries.iter().take(limit).enumerate() {
            let number = (style == Style::Other).then_some((i + 1, i == 0));
            y += entry_block(
                g.as_deref_mut(),
                p,
                Rect::new(r.x, y, r.w, 0.0),
                entry,
                number,
                true,
            );
        }
    }
    if let Some(n) = entries.len().checked_sub(limit).filter(|n| *n > 0) {
        if let Some(g) = g {
            action(
                g,
                p,
                r.x,
                y,
                r.w,
                &tf!("{} tane daha göster", "Show {} more", fmt_n(n as u64)),
                Hit::OzelMore(row.dict),
            );
        }
        y += 27.0;
    }
    y + 6.0 - r.y
}

fn entry_block(
    mut g: Option<&mut Pg<'_>>,
    p: &mut Painter,
    area: Rect,
    e: &ozel::Entry,
    number: Option<(usize, bool)>,
    kind: bool,
) -> f32 {
    let mut x = area.x;
    let mut y = area.y;
    let mut width = area.w;
    let pal = g.as_ref().map(|g| g.c.pal);
    if let Some((num, first)) = number {
        if let Some(pal) = pal {
            let r = Rect::new(x, y, 22.0, 22.0);
            p.rbox(r, 11.0, if first { pal.accent } else { pal.hover });
            p.text_center(
                Face::Semibold,
                11.0,
                r,
                &num.to_string(),
                if first { pal.on_accent } else { pal.text },
            );
        }
        x += 34.0;
        width -= 34.0;
    }
    if !e.source.is_empty() {
        if let Some(pal) = pal {
            p.paragraph(Face::Ui, 11.5, x, y, width, &e.source, pal.accent);
        }
        y += p.paragraph_height(Face::Ui, 11.5, width, &e.source) + 1.0;
    }
    let mut inline_kind = 0.0;
    if kind && !e.group.name().is_empty() {
        let tag = e.group.name();
        if number.is_none() && !e.head.is_empty() {
            let tag_width = p.measure(Face::Ui, 11.5, tag) + 7.0;
            if tag_width < width * 0.30 {
                inline_kind = tag_width;
            }
        }
        if let Some(pal) = pal {
            p.text(
                Face::Ui,
                11.5,
                x,
                y + if inline_kind > 0.0 { 9.0 } else { 8.0 },
                tag,
                pal.accent,
                width,
            );
        }
        if inline_kind == 0.0 {
            y += 16.0;
        }
    }
    let with_sound = !e.audio.is_empty();
    if !e.head.is_empty() {
        let tw = (width - inline_kind - if with_sound { 28.0 } else { 0.0 }).max(1.0);
        if let Some(pal) = pal {
            p.paragraph(
                Face::Semibold,
                13.5,
                x + inline_kind,
                y,
                tw,
                &e.head,
                pal.text,
            );
        }
        let h = p.paragraph_height(Face::Semibold, 13.5, tw, &e.head);
        if with_sound && let Some(g) = g.as_deref_mut() {
            g.icon_btn(
                p,
                Rect::new(x + inline_kind + tw, y, 28.0, 22.0),
                mdshared_ui::glyph::SPEAKER,
                Hit::OzelAudio(e.audio.clone()),
                false,
            );
        }
        y += h + 1.0;
    } else if with_sound {
        if let Some(g) = g {
            g.icon_btn(
                p,
                Rect::new(x, y, 28.0, 22.0),
                mdshared_ui::glyph::SPEAKER,
                Hit::OzelAudio(e.audio.clone()),
                false,
            );
        }
        y += 22.0;
    }
    for line in &e.lines {
        let text = if line.label.is_empty() {
            line.text.clone()
        } else {
            format!("{}: {}", line.label, line.text)
        };
        let size = if line.quote { 12.5 } else { 13.0 };
        let indent = if line.quote { 8.0 } else { 0.0 };
        let room = width - indent;
        let height = p.paragraph_height_wrapped(Face::Ui, size, room, &text, Wrap::Anywhere);
        if let Some(pal) = pal {
            if line.quote {
                p.fill(
                    Rect::new(x, y + 3.0, 1.0, (height - 5.0).max(0.0)),
                    pal.line,
                );
            }
            p.paragraph_wrapped(
                Face::Ui,
                size,
                x + indent,
                y,
                room,
                &text,
                pal.muted,
                Wrap::Anywhere,
            );
        }
        y += height + 2.0;
    }
    if !e.table.is_empty() {
        let col = (width * 0.34).clamp(44.0, 115.0);
        for line in &e.table {
            if let Some(pal) = pal {
                rule(p, pal.line, x, y, width);
                p.paragraph(
                    Face::Semibold,
                    12.0,
                    x,
                    y + 4.0,
                    col - 6.0,
                    &line.label,
                    pal.muted,
                );
                p.paragraph(
                    Face::Ui,
                    13.0,
                    x + col,
                    y + 4.0,
                    width - col,
                    &line.text,
                    pal.text,
                );
            }
            y += p
                .paragraph_height(Face::Ui, 13.0, width - col, &line.text)
                .max(p.paragraph_height(Face::Semibold, 12.0, col - 6.0, &line.label))
                + 8.0;
        }
    }
    if y == area.y {
        if let Some(pal) = pal {
            p.text(
                Face::Ui,
                12.5,
                x,
                y + 9.0,
                tl("Madde metni yok.", "No entry text."),
                pal.muted,
                width,
            );
        }
        y += 20.0;
    }
    (y - area.y).max(if number.is_some() { 22.0 } else { 0.0 }) + 10.0
}

pub(super) fn scoped(s: &Sozluk, g: &mut Pg<'_>, p: &mut Painter, r: Rect) -> f32 {
    let Some(word) = &s.current else { return 0.0 };
    if r.w < 120.0 {
        return 0.0;
    }
    let pal = g.c.pal;
    let scope = s.other.shown_in;
    let name = scope.name();
    let heading_w = p.measure(Face::Semibold, 26.0, word).min(r.w - 44.0);
    p.text(
        Face::Semibold,
        26.0,
        r.x,
        r.y + 16.0,
        word,
        pal.text,
        r.w - 44.0,
    );
    g.icon_btn(
        p,
        Rect::new(r.right() - 30.0, r.y + 1.0, 30.0, 30.0),
        glyph::COPY,
        Hit::CopyHead,
        false,
    );
    let tag_w = p.measure(Face::Semibold, 12.0, name) + 16.0;
    let inline = heading_w + tag_w + 48.0 <= r.w;
    let tag = Rect::new(
        if inline { r.x + heading_w + 10.0 } else { r.x },
        if inline { r.y + 5.0 } else { r.y + 36.0 },
        tag_w.min(r.w),
        23.0,
    );
    p.rbox(tag, 5.0, pal.on);
    p.text(
        Face::Semibold,
        12.0,
        tag.x + 8.0,
        tag.cy(),
        name,
        pal.text,
        tag.w - 16.0,
    );
    let mut y = r.y + if inline { 39.0 } else { 66.0 };
    let count = s.other.rows.iter().map(Row::count).sum::<usize>();
    let active = s.other.rows.iter().filter(|r| r.count() > 0).count();
    let (pending, failed) = flags(&s.other.rows);
    let failed = failed.as_deref();
    let meta = match scope {
        Scope::One(Dict::Ads) => tf!(
            "{} söz · içinde “{word}” geçenler",
            "{} sayings · containing “{word}”",
            fmt_n(count as u64)
        ),
        Scope::One(_) => tf!("{} madde", "{} entries", fmt_n(count as u64)),
        _ => tf!(
            "{} sözlükte {} madde",
            "{} entries in {} dictionaries",
            fmt_n(if en() { count } else { active } as u64),
            fmt_n(if en() { active } else { count } as u64)
        ),
    };
    let meta_w = p.measure(Face::Ui, 12.5, &meta);
    p.text(Face::Ui, 12.5, r.x, y + 11.0, &meta, pal.muted, r.w);
    let back = tl("Tümünde ara", "Search all");
    if meta_w + Link::new(back).measure(p) + 18.0 <= r.w {
        p.text(
            Face::Ui,
            12.5,
            r.x + meta_w + 4.0,
            y + 11.0,
            "·",
            pal.muted,
            8.0,
        );
        action(
            g,
            p,
            r.x + meta_w + 14.0,
            y,
            r.w - meta_w - 14.0,
            back,
            Hit::ScopeClear,
        );
    } else {
        y += 22.0;
        action(g, p, r.x, y, r.w, back, Hit::ScopeClear);
    }
    y += 32.0;
    for row in s.other.rows.iter().filter(|r| r.count() > 0) {
        if scope == Scope::Other {
            heading(g, p, Rect::new(r.x, y, r.w, 36.0), row, true);
            y += 42.0;
        }
        y += body(
            Some(g),
            p,
            Rect::new(r.x, y, r.w, 0.0),
            row,
            if scope == Scope::Other {
                Style::Other
            } else {
                Style::Single
            },
        );
    }
    if pending || failed.is_some() {
        y += live_status(g, p, Rect::new(r.x, y, r.w, 0.0), pending, failed);
    } else if count == 0 {
        let missing = s
            .other
            .rows
            .iter()
            .any(|r| matches!(r.state, State::Missing));
        y += p.paragraph(
            Face::Ui,
            13.0,
            r.x,
            y,
            r.w,
            if missing {
                tl(
                    "Bu söz önbellekte henüz yok.",
                    "This word is not cached yet.",
                )
            } else {
                tl("Bu kapsamda madde yok.", "No entries in this scope.")
            },
            pal.muted,
        );
    }
    y - r.y
}

pub(super) fn settings(s: &Sozluk, g: &mut Pg<'_>, p: &mut Painter, mut card: Rect) -> f32 {
    let pal = g.c.pal;
    let on = s.prefs.ozel;
    let x = card.x + 14.0;
    let width = card.w - 28.0;
    let mut x_chip = x;
    let failed = matches!(s.other.update, Some(OzelEvent::Failed(_)));
    let seeds = if on {
        s.other.seed_counts.as_slice()
    } else {
        &[]
    };
    let seed_space = 21.0 * seeds.len() as f32;
    let status_space = seed_space
        + if failed
            || on
                && matches!(
                    s.other.update,
                    Some(OzelEvent::Checking | OzelEvent::Progress(..) | OzelEvent::Unpublished)
                )
        {
            9.0
        } else {
            0.0
        };
    let mut y_chip = card.y + 146.0 + status_space;
    let mut chips = Vec::new();
    for d in Dict::ALL {
        let label = d.setting();
        let cw = (p.measure(Face::Ui, 12.5, label) + 36.0).min(width);
        if x_chip > x && x_chip + cw > x + width {
            x_chip = x;
            y_chip += 30.0;
        }
        chips.push((Rect::new(x_chip, y_chip, cw, 24.0), label, d));
        x_chip += cw + 6.0;
    }
    let foot = tl(
        "Kapalı: indirilmez ve gösterilmez. Açınca bir kez indirilir, sonra Çevrim dışı sözlük ile birlikte günde bir kez denetlenir.",
        "Off: not downloaded or shown. Turning it on downloads it once; then it is checked daily with the offline dictionary.",
    );
    let foot_h = if on {
        0.0
    } else {
        p.paragraph_height(Face::Ui, 12.0, width, foot) + 12.0
    };
    card.h = y_chip + 76.0 + foot_h - card.y;
    w::card(p, &g.c, card);
    p.text(
        Face::Semibold,
        14.0,
        x,
        card.y + 20.0,
        ozel::title(),
        pal.text,
        width,
    );
    // Its switch is in the Arama group of the switches card above.

    let data_y = card.y + 58.0;
    let line = |p: &mut Painter, y: f32, label: &str, value: &str| {
        let ink = if on { pal.text } else { pal.faint };
        let label_w = width - p.measure(Face::Ui, 12.5, value).min(width * 0.63) - 16.0;
        p.text(
            Face::Ui,
            12.5,
            x,
            y,
            label,
            if on { pal.muted } else { pal.faint },
            label_w,
        );
        let capped = p.elide(Face::Ui, 12.5, value, width * 0.63);
        p.text_right(Face::Ui, 12.5, x + width, y, &capped, ink);
    };
    let bar = Rect::new(x, card.y + 37.0, width, 4.0);
    let mb = |n: u64| crate::lang::decimal(n as f64 / 1_048_576.0, 1);
    if on {
        let status = match &s.other.update {
            Some(OzelEvent::Checking) => Some(tl("Denetleniyor…", "Checking…").into()),
            Some(OzelEvent::Progress(n, Some(total))) => {
                slider::draw_progress(p, &pal, bar, *n as f32 / (*total).max(1) as f32);
                Some(tf!(
                    "İndiriliyor: {} / {} MB",
                    "Downloading: {} of {} MB",
                    mb(*n),
                    mb(*total)
                ))
            }
            Some(OzelEvent::Progress(n, None)) => {
                Some(tf!("İndiriliyor: {} MB", "Downloading: {} MB", mb(*n)))
            }
            Some(OzelEvent::Failed(why)) => Some(tf!(
                "Olmadı: {}",
                "Failed: {}",
                crate::lang::plain_error(why)
            )),
            Some(OzelEvent::Unpublished) => Some(
                tl(
                    "Dosya henüz yayımlanmadı.",
                    "File has not been published yet.",
                )
                .into(),
            ),
            _ => None,
        };
        let indeterminate = matches!(
            s.other.update,
            Some(OzelEvent::Checking | OzelEvent::Progress(_, None))
        );
        let bar_y = g.screen_rect(bar).y;
        if indeterminate && bar_y >= g.clip.y && bar_y < g.clip.bottom() {
            slider::draw_progress_indeterminate(p, &pal, g.anim, "ozel-download", bar);
        }
        let coverage = s.other.installed.as_ref().and_then(|s| s.coverage());
        let fraction = coverage
            .filter(|(cached, total)| *total != 0 && cached <= total)
            .map(|(cached, total)| cached as f64 / total as f64);
        if !matches!(
            s.other.update,
            Some(OzelEvent::Checking | OzelEvent::Progress(..))
        ) && let Some(ratio) = fraction
        {
            slider::draw_progress(p, &pal, bar, ratio as f32);
        }
        let coverage = coverage.map(|(cached, total)| {
            let counts = format!("{} / {}", fmt_n(cached), fmt_n(total));
            if let Some(ratio) = fraction {
                let percent = ratio * 100.0;
                let places = if percent != 0.0 && percent < 0.1 {
                    3
                } else {
                    1
                };
                let percent = crate::lang::decimal(percent, places);
                tf!("{counts} (%{percent})", "{counts} ({percent}%)")
            } else {
                counts
            }
        });
        for (k, (d, n)) in seeds.iter().enumerate() {
            let name = if *d == Dict::Ads {
                d.name()
            } else {
                d.setting()
            };
            line(
                p,
                data_y + 21.0 * k as f32,
                &tf!("Hazır: {}", "Ready: {}", name),
                &fmt_n(*n),
            );
        }
        let data_y = data_y + seed_space;
        line(
            p,
            data_y,
            tl("TDK'den alınan söz", "Words fetched from TDK"),
            coverage.as_deref().unwrap_or("—"),
        );
        line(
            p,
            data_y + 21.0,
            tl("Dosya", "File"),
            &s.other.file_size.map_or_else(
                || tl("Henüz indirilmedi", "Not downloaded yet").into(),
                |n| {
                    if n < 1 << 20 {
                        format!("ozel.sqlite · {} KiB", fmt_n(n.div_ceil(1024)))
                    } else {
                        format!("ozel.sqlite · {} MB", mb(n))
                    }
                },
            ),
        );
        line(
            p,
            data_y + 42.0,
            tl("Son güncelleme", "Last updated"),
            s.other
                .installed
                .as_ref()
                .map(|s| s.written.split_whitespace().next().unwrap_or("—"))
                .unwrap_or("—"),
        );
        if let Some(status) = status {
            p.text(
                Face::Ui,
                11.5,
                x,
                data_y + 63.0,
                &status,
                if failed { pal.warn } else { pal.muted },
                width,
            );
        }
    } else {
        p.rbox(bar, 2.0, pal.line);
        line(
            p,
            data_y,
            tl("TDK'den alınan söz", "Words fetched from TDK"),
            "—",
        );
        line(p, data_y + 21.0, tl("Dosya", "File"), "ozel.sqlite");
        line(p, data_y + 42.0, tl("Son güncelleme", "Last updated"), "—");
        if let Some(OzelEvent::Failed(why)) = &s.other.update {
            p.text(
                Face::Ui,
                11.5,
                x,
                data_y + 63.0,
                &tf!("Olmadı: {}", "Failed: {}", crate::lang::plain_error(why)),
                pal.warn,
                width,
            );
        }
    }
    p.text(
        Face::Ui,
        12.5,
        x,
        card.y + 134.0 + status_space,
        tl("Gösterilecek sözlükler", "Dictionaries to show"),
        if on { pal.muted } else { pal.faint },
        width,
    );

    for (r, text, d) in chips {
        let h = Hit::OzelShow(d);
        let hover = on && g.hovered(&h);
        p.frame(
            r,
            12.0,
            if hover { pal.hover } else { pal.field },
            pal.popup_line,
        );
        let checked = s.prefs.ozel_mask & d.bit() != 0;
        let tick = Tick::new(checked);
        let mut colors = pal;
        if !on {
            colors.accent = pal.faint;
            colors.text = pal.faint;
        }
        draw_tick(
            p,
            &colors,
            Rect::new(r.x + 7.0, r.cy() - 6.5, 13.0, 13.0),
            tick,
        );
        p.text(
            Face::Ui,
            12.5,
            r.x + 25.0,
            r.cy(),
            text,
            colors.text,
            r.w - 29.0,
        );
        if on {
            g.hit(r, h);
        }
    }
    let label = tl("Dosyayı sil", "Delete file");
    let bw = w::text_button_w(p, label);
    let r = Rect::new(x, y_chip + 36.0, bw, 26.0);
    if s.other.can_delete() {
        g.btn(p, r, label, Hit::OzelDelete, false);
    } else {
        p.frame(r, 5.0, pal.field, pal.line);
        p.text_center(Face::Ui, 13.0, r, label, pal.faint);
    }
    if !on {
        p.paragraph(Face::Ui, 12.0, x, y_chip + 70.0, width, foot, pal.muted);
    }
    card.h
}
