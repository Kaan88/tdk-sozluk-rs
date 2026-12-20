//! Every frame, drawn whole: the title row with the theme and size switches, the search bar,
//! the tabs with their sliding underline, the page (fading and sliding in when it changes), the
//! status strip and the toast.

use crate::lang::{en, tl};
use crate::tf;
use std::time::{Duration, Instant};

use mdshared_text::bitmap::Bitmap;
use mdshared_text::image::Image;
use mdshared_ui::anim::{Animator, fluent};
use mdshared_ui::chrome::{self, WinButton};
use mdshared_ui::gfx::{Face, Gfx, Painter, Rect, Wrap, mix};
use mdshared_ui::glyph;
use mdshared_ui::host::Cx;
use mdshared_ui::keys::label;
use mdshared_ui::overlay::Bubble;
use mdshared_ui::textfield::{FieldColors, TextField};

use crate::app::settings_keys::{Stop, stop_of};
use crate::app::{Field, HAS_BACKDROP, Hit, Msg, Sozluk, Tab};
use crate::check::Kind;
use crate::dict::{Entry, Lookup, word_types};
use crate::download::Event;
use crate::theme::{self, Colors, Mode};
use crate::turkish::{letters, lower};
use crate::widgets::{self as w, RADIUS};

mod other;

const TITLE_H: f32 = chrome::TITLE_H;
const BAR_H: f32 = 50.0;
const TABS_H: f32 = 36.0;
const STATUS_H: f32 = 28.0;
const BOOK: &str = "M2.5 3h4a1.5 1.5 0 0 1 1.5 1.5v9a1.5 1.5 0 0 0-1.5-1.5h-4zM13.5 3h-4A1.5 1.5 0 0 0 8 4.5v9a1.5 1.5 0 0 1 1.5-1.5h4z";
const LEFT: &str = "M10.2 3.5L5.7 8l4.5 4.5";
const STAR: &str = "M8 1.8l1.9 3.9 4.3.6-3.1 3 .7 4.3L8 11.6l-3.8 2 .7-4.3-3.1-3 4.3-.6z";

/// The menu bar's glyph on macOS: the logo's book, black on transparency with its shape in the
/// alpha, `side` px square (18 for a screen of one pixel a point, 36 for one of two). The
/// system reads the alpha only and draws the shape in the menu bar's colour.
pub fn tray_glyph(gfx: &mut Gfx, side: u32) -> Option<Image> {
    // White on black, so that each pixel's brightness is its coverage.
    let mut bmp = Bitmap::new(side, side);
    let s = side as f32;
    // The book is 11 of the icon grid's 16 units wide, and sits a quarter unit below its middle.
    let size = s * 20.0 / 18.0;
    let cy = s / 2.0 - size / 64.0;
    Painter::new(&mut bmp, gfx, 1.0).icon(BOOK, size, s / 2.0, cy, [255; 3]);
    let (pixels, _) = bmp.pixels.as_chunks::<4>();
    let rgba = pixels.iter().flat_map(|p| [0, 0, 0, p[1]]).collect();
    Image::new(side, side, rgba)
}

/// The smallest rectangle round both.
fn union(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    Rect::new(
        x0,
        y0,
        a.right().max(b.right()) - x0,
        a.bottom().max(b.bottom()) - y0,
    )
}

/// Intersection of two rectangles (empty when apart).
fn meet(a: Rect, b: Rect) -> Rect {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// What a page needs while it draws: the colours, the animator, and where its hits go (moved by
/// the scroll, cut to the page).
struct Pg<'a> {
    c: Colors,
    anim: &'a mut Animator,
    hits: Vec<(Rect, Hit)>,
    /// Where each other-dictionary row sits in the page, unscrolled and not cut (for `--demo-action`).
    rows_y: Vec<(crate::ozel::Dict, f32)>,
    dx: f32,
    dy: f32,
    clip: Rect,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    /// While the Settings page draws: its controls in order, unscrolled and not cut, for the
    /// keyboard (`settings_keys`).
    stops: Option<Vec<Stop>>,
}

impl Pg<'_> {
    fn screen_rect(&self, r: Rect) -> Rect {
        Rect::new(r.x + self.dx, r.y + self.dy, r.w, r.h)
    }

    fn hit(&mut self, r: Rect, h: Hit) {
        if let Some(stops) = &mut self.stops
            && let Some(hit) = stop_of(&h)
        {
            // The segments of one control are one stop, the union of theirs.
            match stops.last_mut() {
                Some(last) if last.hit == hit => {
                    let u = union(last.rect, r);
                    (last.rect, last.ring) = (u, u);
                }
                _ => stops.push(Stop {
                    hit,
                    rect: r,
                    ring: r,
                    radius: RADIUS,
                }),
            }
        }
        let r = meet(self.screen_rect(r), self.clip);
        if r.w > 0.0 && r.h > 0.0 {
            self.hits.push((r, h));
        }
    }
    /// The focus ring of the control just registered goes round `r` instead (a switch row's
    /// round its switch).
    fn ring_at(&mut self, r: Rect, radius: f32) {
        if let Some(last) = self.stops.as_mut().and_then(|s| s.last_mut()) {
            (last.ring, last.radius) = (r, radius);
        }
    }
    fn hovered(&self, h: &Hit) -> bool {
        self.hover.as_ref() == Some(h)
    }
    fn pressed(&self, h: &Hit) -> bool {
        self.pressed.as_ref() == Some(h)
    }
    fn icon_btn(&mut self, p: &mut Painter, r: Rect, g: &str, h: Hit, on: bool) {
        let (hv, pr) = (self.hovered(&h), self.pressed(&h));
        w::icon_button(p, self.anim, &self.c, r, g, h.clone(), hv, pr, on);
        self.hit(r, h);
    }
    fn btn(&mut self, p: &mut Painter, r: Rect, label: &str, h: Hit, primary: bool) {
        let (hv, pr) = (self.hovered(&h), self.pressed(&h));
        w::text_button(p, self.anim, &self.c, r, label, h.clone(), hv, pr, primary);
        self.hit(r, h);
    }
    /// A row that lights under the pointer.
    fn row(&mut self, p: &mut Painter, r: Rect, h: Hit) {
        let t = w::hover_t(self.anim, h.clone(), self.hovered(&h));
        if t > 0.0 {
            p.rbox_a(r, RADIUS, self.c.pal.hover, t);
        }
        self.hit(r, h);
    }
    fn chips(
        &mut self,
        p: &mut Painter,
        x: f32,
        y: f32,
        width: f32,
        labels: &[String],
        id: &str,
        open: bool,
    ) -> f32 {
        let hov = labels
            .iter()
            .position(|l| self.hovered(&Hit::Open(l.clone())));
        let (rects, h) = w::chip_rows(p, self.anim, &self.c, x, y, width, labels, hov, id);
        if open {
            for (r, l) in rects.into_iter().zip(labels) {
                self.hit(r, Hit::Open(l.clone()));
            }
        }
        h
    }
}

pub fn subtitle_text(text: &str) -> String {
    // An .srt: cue numbers and timecodes go, tags go; the lines stay.
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.contains("-->") || (!t.is_empty() && t.chars().all(|c| c.is_ascii_digit())) {
            continue;
        }
        let mut clean = String::new();
        let mut skip = 0u8;
        for ch in t.chars() {
            match ch {
                '<' | '{' => skip += 1,
                '>' | '}' if skip > 0 => skip -= 1,
                _ if skip == 0 => clean.push(ch),
                _ => {}
            }
        }
        out.push(clean);
    }
    let joined = out.join("\n");
    joined.trim().to_string()
}

/// The synonyms TDK lists in its meanings: the words after the last `;`, and `► x` redirects,
/// kept when they are headwords.
pub fn synonyms(ix: &crate::dict::Index, entries: &[Entry]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in entries {
        for m in &e.meanings {
            // TDK's own list for the meaning (`/gts-yeni`), as it gives it.
            for word in &m.synonyms {
                if lower(word) != lower(&e.headword) && !out.iter().any(|o| lower(o) == lower(word))
                {
                    out.push(word.clone());
                }
            }
            let t = m.text.trim();
            let parts: Vec<String> = if !m.targets.is_empty() {
                // `/gts-yeni` names the targets one by one: a headword with a comma stays one.
                m.targets.clone()
            } else if let Some(r) = t.strip_prefix('►') {
                r.split(',').map(str::to_string).collect()
            } else if let Some((_, r)) = t.rsplit_once(';') {
                r.split(',').map(str::to_string).collect()
            } else {
                continue;
            };
            for part in parts {
                // `/gts-yeni` ends its texts with a full stop: `…; mis.`
                let word = part
                    .trim()
                    .trim_end_matches(|c: char| {
                        c == ')'
                            || c.is_ascii_digit()
                            || c == '('
                            || c == 'I'
                            || c == 'V'
                            || c == ' '
                            || c == '.'
                    })
                    .trim();
                let word = word.split(" (").next().unwrap_or(word).trim();
                if !word.is_empty()
                    && ix.contains(word)
                    && lower(word) != lower(&e.headword)
                    && !out.iter().any(|o| lower(o) == lower(word))
                {
                    out.push(
                        ix.exact(word)
                            .first()
                            .map(|x| x.to_string())
                            .unwrap_or(word.to_string()),
                    );
                }
            }
        }
    }
    out
}

/// TDK's own antonyms of the meanings (`/gts-yeni`), each once, apart from the synonyms and the
/// word itself.
pub fn antonyms(entries: &[Entry], synonyms: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in entries {
        for word in e.meanings.iter().flat_map(|m| &m.antonyms) {
            let l = lower(word);
            if l != lower(&e.headword)
                && !out.iter().any(|o| lower(o) == l)
                && !synonyms.iter().any(|o| lower(o) == l)
            {
                out.push(word.clone());
            }
        }
    }
    out
}

/// The timer that looks, while the window is in full screen on macOS, whether it still is.
pub const FULL_SCREEN_LOOK: &str = "full-screen";
pub const FULL_SCREEN_EVERY: Duration = Duration::from_millis(250);

/// What the left end and the right end of the title row hold.
struct TitleRow {
    /// The small logo before the name.
    logo: bool,
    /// Where the application's name starts.
    name_x: f32,
    /// The application's own close, maximize and minimise buttons (and with them the room they
    /// take from the switches).
    caption_buttons: bool,
}

/// The title row for a window with the system's frame (`native`, macOS:
/// [`chrome::NATIVE_FRAME`]) or one the application draws whole. With the system's frame there
/// is no logo and there are no window buttons of ours, and the name starts after the system's
/// three buttons, except in full screen, where the system hides them.
fn title_row(native: bool, full_screen: bool) -> TitleRow {
    TitleRow {
        logo: !native,
        name_x: match (native, full_screen) {
            (false, _) => 38.0,
            (true, false) => chrome::TABS_LEFT,
            (true, true) => 13.0,
        },
        caption_buttons: !native,
    }
}

pub fn frame(s: &mut Sozluk, cx: &mut Cx<'_, Msg>, p: &mut Painter) {
    let (ww, wh) = cx.size();
    let maximized = cx.maximized();
    let focused = cx.focused();
    let now = cx.now();
    let full = s.full();
    let full_reading = full && (!s.prefs.ozel || ww >= 760.0);
    let target = Colors::of(s.dark());
    let frosted = cx.frosted();
    // Only the system's frame changes with full screen (its buttons are hidden there); the
    // application has no full screen of its own anywhere else.
    let full_screen = chrome::NATIVE_FRAME && cx.window().fullscreen().is_some();
    let anim = cx.anim();
    let c = theme::animated(anim, &target);
    let pal = c.pal;
    let win = Rect::new(0.0, 0.0, ww, wh);
    p.fill(win, pal.page);

    let mut g = Pg {
        c,
        anim,
        hits: Vec::new(),
        rows_y: Vec::new(),
        dx: 0.0,
        dy: 0.0,
        clip: win,
        hover: s.hover.clone(),
        pressed: s.pressed.clone(),
        stops: None,
    };
    // Lets Mica or Acrylic through a chrome region once it is drawn; whatever is drawn over it
    // afterwards with an opaque fill (the search field, the toast) stays opaque.
    let frost = |p: &mut Painter, r: Rect| {
        if frosted {
            let d = p.dev_rect(r);
            mdshared_ui::frost::mark(p.bmp, d);
        }
    };

    // ---- title row ----
    let title = Rect::new(0.0, 0.0, ww, TITLE_H);
    p.fill(title, pal.title);
    g.hit(title, Hit::Title);
    let row = title_row(chrome::NATIVE_FRAME, full_screen);
    if row.logo {
        // The logo in small: the accent tile and the white book.
        let tile = Rect::new(13.0, title.cy() - 9.0, 18.0, 18.0);
        p.rbox(tile, 4.5, pal.accent);
        p.icon(BOOK, 13.0, tile.cx(), tile.cy() + 0.5, pal.on_accent);
    }
    let name_w = p.text(
        Face::Semibold,
        13.0,
        row.name_x,
        title.cy(),
        "Sözlük",
        pal.text,
        80.0,
    );
    if full && let Some(cur) = &s.current {
        let x = row.name_x + name_w + 8.0;
        // With the system's frame the name starts further right: the word stops before the
        // theme switch, which starts 202 px from the window's right edge there.
        let room = if row.caption_buttons {
            260.0
        } else {
            (ww - 210.0 - x).clamp(0.0, 260.0)
        };
        p.text(
            Face::Ui,
            13.0,
            x,
            title.cy(),
            &if s.other.shown_in == crate::ozel::Scope::Other {
                tf!("· {cur} · öbür sözlükler", "· {cur} · other dictionaries")
            } else {
                format!("· {}", s.other.shown_in.label_word(cur))
            },
            pal.muted,
            room,
        );
    }
    let buttons: Vec<WinButton> = if !row.caption_buttons {
        Vec::new()
    } else if full {
        vec![WinButton::Close, WinButton::Max, WinButton::Min]
    } else {
        vec![WinButton::Close, WinButton::Min]
    };
    let mut right = ww;
    for (n, b) in buttons.iter().enumerate() {
        let r = chrome::win_button_rect(ww, n);
        right = r.x;
        let h = match b {
            WinButton::Close => Hit::Close,
            WinButton::Max => Hit::Max,
            WinButton::Min => Hit::Min,
        };
        chrome::draw_win_button(p, &pal, *b, r, maximized, g.hovered(&h), g.pressed(&h));
        g.hit(r, h);
    }
    // Always on top.
    let pin = Rect::new(right - 38.0, 6.0, 30.0, 28.0);
    g.icon_btn(p, pin, glyph::PIN, Hit::OnTop, s.prefs.on_top);
    // Compact | Full.
    let size_r = Rect::new(pin.x - 66.0, 6.0, 60.0, 28.0);
    let hov = match &g.hover {
        Some(Hit::Size(f)) => Some(*f as usize),
        _ => None,
    };
    let segs = w::segmented_icons(
        p,
        g.anim,
        &g.c,
        size_r,
        &[glyph::PAGE_NARROW, glyph::PAGE_WIDE],
        full as usize,
        hov,
        "size",
    );
    g.hit(segs[0], Hit::Size(false));
    g.hit(segs[1], Hit::Size(true));
    // System | Light | Dark.
    let theme_r = Rect::new(size_r.x - 98.0, 6.0, 90.0, 28.0);
    let hov = match &g.hover {
        Some(Hit::Theme(i)) => Some(*i),
        _ => None,
    };
    let segs = w::segmented_icons(
        p,
        g.anim,
        &g.c,
        theme_r,
        &[glyph::SYSTEM, glyph::SUN, glyph::MOON],
        s.prefs.mode.index(),
        hov,
        "theme",
    );
    for (i, r) in segs.into_iter().enumerate() {
        g.hit(r, Hit::Theme(i));
    }
    let mut max = chrome::win_button_rect(ww, 1);
    if full && !maximized {
        max.y += mdshared_ui::window::EDGE;
        max.h -= mdshared_ui::window::EDGE;
    }

    frost(p, title);

    // ---- search bar ----
    let bar = Rect::new(0.0, TITLE_H, ww, BAR_H);
    p.fill(bar, pal.bar);
    let back = Rect::new(8.0, bar.y + 10.0, 30.0, 30.0);
    let fwd = Rect::new(40.0, bar.y + 10.0, 30.0, 30.0);
    let can_back = !s.back.is_empty();
    let can_fwd = !s.forward.is_empty();
    g.icon_btn(p, back, LEFT, Hit::Back, false);
    g.icon_btn(p, fwd, glyph::RIGHT, Hit::Forward, false);
    if !can_back {
        p.rbox_a(back, RADIUS, pal.bar, 0.6);
    }
    if !can_fwd {
        p.rbox_a(fwd, RADIUS, pal.bar, 0.6);
    }
    frost(p, bar);
    let field_w = if full {
        (ww - 90.0).min(560.0)
    } else {
        ww - 86.0
    };
    let field = Rect::new(76.0, bar.y + 8.0, field_w, 34.0);
    let search_focus = s.focus == Some(Field::Search) && (focused || s.demo_capture());
    let ft = w::hover_t(g.anim, "search-focus", search_focus);
    p.frame(field, RADIUS, pal.field, pal.line);
    let under = Rect::new(field.x + 1.0, field.bottom() - 2.0, field.w - 2.0, 2.0);
    // The accent line grows from the middle as the field takes the keyboard.
    let grow = under.w * ft;
    p.fill(
        Rect::new(under.cx() - grow / 2.0, under.y, grow, 2.0),
        pal.accent,
    );
    p.icon(glyph::SEARCH, 14.0, field.x + 16.0, field.cy(), pal.muted);
    let scope_w = if s.prefs.ozel {
        other::scope_field(s, &mut g, p, field)
    } else {
        0.0
    };
    let inner = Rect::new(
        field.x + 32.0,
        field.y + 4.0,
        field.w - 32.0 - 34.0 - scope_w,
        field.h - 8.0,
    );
    s.search_area = g.screen_rect(inner);
    let colors = FieldColors {
        text: pal.text,
        placeholder: pal.muted,
        selection: pal.selection,
        caret: pal.text,
    };
    s.search.draw_blinking(
        p,
        g.anim,
        "search",
        s.blink,
        inner,
        Face::Ui,
        14.0,
        &colors,
        &tf!("TDK'de ara  ({})", "Search TDK  ({})", label("Ctrl+K")),
        search_focus,
    );
    let frame = Rect::new(field.x, field.y, field.w - 32.0 - scope_w, field.h);
    s.search_frame = g.screen_rect(frame);
    g.hit(frame, Hit::Search);
    if !s.search.is_empty() {
        let x = Rect::new(field.right() - 32.0 - scope_w, field.y + 3.0, 28.0, 28.0);
        g.icon_btn(p, x, glyph::CLOSE, Hit::ClearSearch, false);
    }

    // ---- tabs ----
    let tabs = Rect::new(0.0, bar.bottom(), ww, TABS_H);
    p.fill(tabs, pal.bar);
    p.fill(Rect::new(0.0, tabs.bottom() - 1.0, ww, 1.0), pal.line);
    let tab_w = if full {
        120.0
    } else {
        (ww - 16.0) / Tab::ALL.len() as f32
    };
    let mut ul = Rect::new(0.0, 0.0, 0.0, 0.0);
    for (i, t) in Tab::ALL.iter().enumerate() {
        let r = Rect::new(8.0 + i as f32 * tab_w, tabs.y, tab_w, TABS_H - 1.0);
        let h = Hit::Tab(*t);
        let hv = w::hover_t(g.anim, h.clone(), g.hovered(&h));
        let on = *t == s.tab;
        let label = match t {
            Tab::Pinned if !s.prefs.pinned.is_empty() => {
                tf!("Sabitlenen {}", "Pinned {}", s.prefs.pinned.len())
            }
            Tab::Check if !s.findings().is_empty() => {
                tf!("Denetle {}", "Check {}", s.findings().len())
            }
            _ => t.label().to_string(),
        };
        let face = if on { Face::Semibold } else { Face::Ui };
        // In the narrowest window a count may not fit beside the name.
        let (label, tw) = match p.measure(face, 13.0, &label) {
            tw if tw <= r.w - 4.0 => (label, tw),
            _ => {
                let name = p.elide(face, 13.0, t.label(), r.w - 4.0);
                let tw = p.measure(face, 13.0, &name);
                (name, tw)
            }
        };
        let ink = if on {
            pal.text
        } else {
            mix(pal.muted, pal.text, hv)
        };
        p.text(face, 13.0, r.cx() - tw / 2.0, r.cy(), &label, ink, r.w);
        if on {
            ul = Rect::new(r.cx() - tw / 2.0 - 4.0, tabs.bottom() - 3.0, tw + 8.0, 3.0);
        }
        g.hit(r, h);
    }
    let ul: Rect = g.anim.value("tab-underline", ul, w::slide());
    p.rbox(ul, 1.5, pal.accent);
    frost(p, tabs);

    // ---- page ----
    let page = Rect::new(0.0, tabs.bottom(), ww, wh - tabs.bottom() - STATUS_H);
    let t: f32 = g
        .anim
        .value_from(("page", s.page_epoch), 0.0_f32, 1.0, fluent::PAGE);
    let clip = p.clip(page);
    let snap = p.snapshot(page);
    let i = s.tab.index();
    // A dragged scrollbar moves the page with the pointer, not after it.
    let motion = if s.scroll_grab.is_some() {
        mdshared_ui::anim::Motion::SNAP
    } else {
        w::slide()
    };
    let scroll: f32 = g.anim.value(("scroll", i), s.scroll[i], motion);
    let (dx, rise) = if s.page_dir == 0.0 {
        (0.0, 10.0 * (1.0 - t))
    } else {
        (22.0 * (1.0 - t) * s.page_dir, 0.0)
    };
    let origin = p.offset(dx, rise - scroll);
    g.dx = dx;
    g.dy = rise - scroll;
    g.clip = page;
    let content_h = match s.tab {
        Tab::Lookup => draw_lookup(s, &mut g, p, page, full_reading),
        Tab::Check => draw_check(s, &mut g, p, page),
        Tab::Pinned => draw_pinned(s, &mut g, p, page),
        Tab::Reverse => draw_reverse(s, &mut g, p, page),
        Tab::Database => {
            g.stops = Some(Vec::new());
            let h = draw_database(s, &mut g, p, page, focused);
            s.settings_keys.frame(g.stops.take().unwrap_or_default());
            // The toolkit's ring, over the control, while the keyboard moved the focus there.
            if let Some(stop) = s.settings_keys.ring() {
                mdshared_ui::focus::draw_ring(p, &pal, stop.ring, stop.radius);
            }
            h
        }
    };
    s.page_top = page.y;
    p.restore_offset(origin);
    if t < 1.0 {
        p.fade(&snap, t);
    }
    // The side panes of the full window are chrome too; marked after the page's fade, which
    // would write over the marks.
    if full_reading && s.tab == Tab::Lookup {
        frost(p, Rect::new(0.0, page.y, 250.0, page.h));
        frost(p, Rect::new(page.right() - 290.0, page.y, 290.0, page.h));
    }
    s.content_h = content_h;
    s.view_h = page.h;
    let max_scroll = (content_h - page.h).max(0.0);
    if s.scroll[i] > max_scroll {
        s.scroll[i] = max_scroll;
    }
    // The overlay scrollbar while there is more than a page; it widens under the pointer and
    // while dragged, and can be pressed and dragged (`Hit::Scrollbar`).
    s.scroll_track = None;
    let mut bar = None;
    if content_h > page.h + 1.0 {
        let frac = page.h / content_h;
        let th = (page.h * frac).max(28.0);
        let ty = page.y + (page.h - th) * (scroll / max_scroll.max(1.0)).clamp(0.0, 1.0);
        let wide = g.anim.toggle(
            "scrollbar-wide",
            s.scroll_grab.is_some() || g.hovered(&Hit::Scrollbar),
            w::slide(),
        );
        let bw = 3.0 + 3.0 * wide;
        p.rbox_a(
            Rect::new(ww - 3.0 - bw, ty, bw, th),
            bw / 2.0,
            pal.thumb,
            0.7 + 0.2 * wide,
        );
        s.scroll_track = Some((page.y, page.h, th));
        bar = Some(Rect::new(ww - 14.0, page.y, 14.0, page.h));
    }
    p.restore(clip);
    g.dx = 0.0;
    g.dy = 0.0;
    g.clip = win;
    // Clicks on the empty page take the keyboard from the fields.
    g.hits.insert(0, (page, Hit::Content));
    if let Some(bar) = bar {
        g.hits.push((bar, Hit::Scrollbar));
    }

    // ---- status strip ----
    let st = Rect::new(0.0, wh - STATUS_H, ww, STATUS_H);
    p.fill(st, pal.pane);
    p.fill(Rect::new(0.0, st.y, ww, 1.0), pal.line);
    let (dot, mut text) = status_text(s);
    if s.prefs.ozel
        && let Some(snapshot) = &s.other.installed
    {
        if let Some(n) = snapshot.words_cached {
            text.push_str(&tf!(
                " · öbür sözlükler: {} söz",
                " · other dictionaries: {} words",
                fmt_n(n)
            ));
        } else if let Some(n) = snapshot.entries {
            text.push_str(&tf!(
                " · öbür sözlükler: {} madde",
                " · other dictionaries: {} entries",
                fmt_n(n)
            ));
        }
    }
    p.rbox(
        Rect::new(12.0, st.cy() - 3.5, 7.0, 7.0),
        3.5,
        if dot { c.success } else { c.tag },
    );
    let hint = match s.tab {
        Tab::Lookup if s.prefs.ozel => tl("Alt+↓ kapsam", "Alt+↓ scope").into(),
        Tab::Lookup => tf!(
            "{} sabitle · {} kopyala",
            "{} pin · {} copy",
            label("Ctrl+D"),
            label("Ctrl+Shift+C")
        ),
        Tab::Check => tf!(
            "{} tümünü düzelt · .srt bırakın",
            "{} fix all · drop an .srt",
            label("Ctrl+Enter")
        ),
        Tab::Pinned => tf!("{}–5 sekme değiştir", "{}–5 switch tabs", label("Ctrl+1")),
        Tab::Reverse => tf!(
            "Enter ilkini aç · {}–5 sekme değiştir",
            "Enter opens the first · {}–5 switch tabs",
            label("Ctrl+1")
        ),
        Tab::Database if HAS_BACKDROP => tf!(
            "{} tema · {} arka plan",
            "{} theme · {} backdrop",
            label("Ctrl+T"),
            label("Ctrl+B")
        ),
        Tab::Database => tf!("{} tema", "{} theme", label("Ctrl+T")),
    };
    // The status text has the strip to itself unless the key hint fits beside the whole of it,
    // or beside half the strip: the two never run into each other, and the status comes first.
    let hw = p.measure(Face::Ui, 12.0, &hint);
    let tw = p.measure(Face::Ui, 12.0, &text);
    let room = ww - 26.0 - 12.0;
    let show_hint = hw < ww * 0.45 && room - hw - 16.0 >= tw.min(ww * 0.5);
    let text_w = if show_hint { room - hw - 16.0 } else { room };
    p.text(Face::Ui, 12.0, 26.0, st.cy(), &text, pal.muted, text_w);
    if show_hint {
        p.text(
            Face::Ui,
            12.0,
            ww - hw - 12.0,
            st.cy(),
            &hint,
            pal.muted,
            f32::INFINITY,
        );
    }
    frost(p, st);

    // ---- toast ----
    if let Some(toast) = &s.toast {
        let shown = toast.until > now;
        let tt = g.anim.presence("toast", shown, fluent::ENTER, fluent::EXIT);
        let b = Bubble::toast(p, &toast.text, Rect::new(0.0, 0.0, ww, wh - STATUS_H));
        b.draw_presence(p, &pal, tt);
        if !shown && tt <= 0.0 {
            s.toast = None;
        }
    }
    if let Some(menu) = &mut s.other.menu {
        menu.draw_in(p, &pal, win);
    } else if s.prefs.ozel
        && s.tab == Tab::Lookup
        && s.showing_results()
        && s.focus == Some(Field::Search)
    {
        other::suggestions(s, &mut g, p, field);
    }
    // ---- a field's right-click menu, over everything ----
    for input in &mut s.field_inputs {
        input.draw_menu(p, &pal, win);
    }
    s.hits = g.hits;
    s.rows_y = g.rows_y;
    cx.set_maximize_button((full && !chrome::NATIVE_FRAME).then_some(max));
    // Leaving full screen on macOS can bring no event after the window says it has left, so
    // while a frame is drawn for full screen the window is asked again shortly.
    if full_screen {
        cx.timer_at(FULL_SCREEN_LOOK, now + FULL_SCREEN_EVERY);
    }
    // The colours of this frame are what the chrome was drawn in: the backdrop takes out that
    // flat colour, so it follows the theme while it glides.
    cx.set_backdrop(s.prefs.backdrop, &pal);
}

/// Where the crawl's file may be put, as this platform names the places.
fn no_db_text() -> &'static str {
    if cfg!(windows) {
        tl(
            "gtsy.sqlite bulunamadı. Tarama dosyasını sozluk.exe'nin yanına ya da %LOCALAPPDATA%\\sozluk klasörüne koyun ya da SOZLUK_GTSY_DB'yi ayarlayın.",
            "No gtsy.sqlite found. Put the crawl's file next to sozluk.exe or in %LOCALAPPDATA%\\sozluk, or set SOZLUK_GTSY_DB.",
        )
    } else if cfg!(target_os = "macos") {
        tl(
            "gtsy.sqlite bulunamadı. Tarama dosyasını sozluk'un yanına ya da ~/Library/Application Support/sozluk klasörüne koyun ya da SOZLUK_GTSY_DB'yi ayarlayın.",
            "No gtsy.sqlite found. Put the crawl's file next to sozluk or in ~/Library/Application Support/sozluk, or set SOZLUK_GTSY_DB.",
        )
    } else {
        tl(
            "gtsy.sqlite bulunamadı. Tarama dosyasını sozluk'un yanına ya da ~/.local/share/sozluk ($XDG_DATA_HOME/sozluk) klasörüne koyun ya da SOZLUK_GTSY_DB'yi ayarlayın.",
            "No gtsy.sqlite found. Put the crawl's file next to sozluk or in ~/.local/share/sozluk ($XDG_DATA_HOME/sozluk), or set SOZLUK_GTSY_DB.",
        )
    }
}

fn status_text(s: &Sozluk) -> (bool, String) {
    let n = s.ix.len();
    let all_asked = |c| {
        let (asked, whole) = crate::dict::crawl_progress(c, s.crawl_words, s.ix.builtin_len());
        asked >= whole
    };
    match s.counts {
        Some(c) if all_asked(c) => (
            true,
            tf!(
                "Çevrim dışı · {} sözcük, tüm maddeler",
                "Offline · {} words, all entries",
                fmt_n(n as u64)
            ),
        ),
        Some((ok, _, _)) => (
            true,
            tf!(
                "Çevrim dışı · {} sözcük · {} madde",
                "Offline · {} words · {} entries",
                fmt_n(n as u64),
                fmt_n(ok)
            ),
        ),
        None => (
            false,
            tf!(
                "{} sözcük · maddeler sozluk.gov.tr'den",
                "{} words · entries from sozluk.gov.tr",
                fmt_n(n as u64)
            ),
        ),
    }
}

pub fn fmt_n(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(if en() { ',' } else { '.' });
        }
        out.push(ch);
    }
    out
}

// ---- Look up ----------------------------------------------------------------------------------

fn draw_lookup(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, page: Rect, full: bool) -> f32 {
    if full {
        let left = Rect::new(0.0, page.y, 250.0, page.h);
        let right_w = 290.0;
        let right = Rect::new(page.right() - right_w, page.y, right_w, page.h);
        // The side panes stay put while the middle scrolls: draw them outside the scroll.
        let dy = g.dy;
        let o = p.offset(0.0, -dy);
        g.dy = 0.0;
        p.fill(left, g.c.pal.pane);
        p.fill(
            Rect::new(left.right() - 1.0, left.y, 1.0, left.h),
            g.c.pal.line,
        );
        draw_side_list(s, g, p, left.inset(6.0));
        p.fill(right, g.c.pal.pane);
        p.fill(Rect::new(right.x, right.y, 1.0, right.h), g.c.pal.line);
        draw_side_tools(
            s,
            g,
            p,
            Rect::new(
                right.x + 14.0,
                right.y + 14.0,
                right.w - 28.0,
                right.h - 28.0,
            ),
        );
        p.restore_offset(o);
        g.dy = dy;
        let mid = Rect::new(
            left.right() + 36.0,
            page.y + 24.0,
            right.x - left.right() - 72.0,
            page.h,
        );
        if s.prefs.ozel && !s.other.shown_in.gts() {
            return other::scoped(s, g, p, mid) + 48.0;
        }
        let mut h = draw_entry(s, g, p, mid, true);
        h += draw_notes(s, g, p, mid.x, mid.y + h, mid.w);
        if s.prefs.ozel {
            h += other::card(s, g, p, Rect::new(mid.x, mid.y + h, mid.w, 0.0));
        }
        return h + 48.0;
    }
    if s.showing_results() && !s.prefs.ozel {
        return draw_results(s, g, p, page.inset(8.0)) + 16.0;
    }
    let area = Rect::new(page.x + 16.0, page.y + 16.0, page.w - 32.0, page.h);
    if s.prefs.ozel && !s.other.shown_in.gts() {
        return other::scoped(s, g, p, area) + 24.0;
    }
    // The compact view has no "Alt yazı için" section (its synonym and antonym chips were
    // removed 2026-11-30; TODO.md asks for a review): the meanings' own lines still name them.
    let mut h = draw_entry(s, g, p, area, false);
    // The foot of the page.
    h += draw_notes(s, g, p, area.x, area.y + h, area.w);
    if s.prefs.ozel {
        h += other::card(s, g, p, Rect::new(area.x, area.y + h, area.w, 0.0));
    }
    h + 24.0
}

/// What a `►` meaning opens: the targets `/gts-yeni` names one by one (a headword may have a comma
/// in it), else, for the old shape, the one target its text says (before a ` (` note).
pub fn redirect_targets(m: &crate::dict::Meaning, text_after_arrow: &str) -> Vec<String> {
    if !m.targets.is_empty() {
        return m.targets.clone();
    }
    let t = text_after_arrow
        .trim()
        .split(" (")
        .next()
        .unwrap_or("")
        .trim();
    if t.is_empty() {
        Vec::new()
    } else {
        vec![t.to_string()]
    }
}
fn draw_results(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, area: Rect) -> f32 {
    let pal = g.c.pal;
    if s.results.is_empty() {
        p.text(
            Face::Ui,
            13.0,
            area.x + 10.0,
            area.y + 20.0,
            tl("Böyle başlayan madde yok.", "No headword starts so."),
            pal.muted,
            area.w,
        );
        return 40.0;
    }
    let row_h = 32.0;
    let sel_y: f32 = g
        .anim
        .value("result-sel", area.y + s.sel as f32 * row_h, w::slide());
    p.rbox(
        Rect::new(area.x, sel_y, area.w, row_h - 2.0),
        RADIUS,
        pal.on,
    );
    for (i, r) in s.results.clone().iter().enumerate() {
        let row = Rect::new(area.x, area.y + i as f32 * row_h, area.w, row_h - 2.0);
        if i != s.sel {
            g.row(p, row, Hit::Result(i));
        } else {
            g.hit(row, Hit::Result(i));
        }
        let face = if i == s.sel { Face::Semibold } else { Face::Ui };
        p.text(
            face,
            13.5,
            row.x + 10.0,
            row.cy(),
            r,
            pal.text,
            row.w - 120.0,
        );
        if s.prefs.is_pinned(r) {
            p.icon(STAR, 12.0, row.right() - 16.0, row.cy(), pal.accent);
        }
    }
    s.results.len() as f32 * row_h
}

fn recent_items(history: &[String], scoped: bool, limit: usize) -> Vec<(String, Hit)> {
    let mut seen = std::collections::HashSet::new();
    history
        .iter()
        .filter_map(|key| {
            let (word, scope) = crate::ozel::recent(key);
            if scoped {
                Some((scope.label_word(word), Hit::Recent(word.into(), scope)))
            } else {
                seen.insert(word)
                    .then(|| (word.into(), Hit::Open(word.into())))
            }
        })
        .take(limit)
        .collect()
}

fn draw_side_list(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, area: Rect) {
    let pal = g.c.pal;
    let mut y = area.y + 4.0;
    let row_h = 30.0;
    let section = |p: &mut Painter,
                   g: &mut Pg<'_>,
                   y: &mut f32,
                   title: &str,
                   items: &[String],
                   cur: Option<&str>| {
        w::label(p, &g.c, area.x + 8.0, *y + 4.0, title);
        *y += 26.0;
        for it in items {
            if *y + row_h > area.bottom() {
                break;
            }
            let r = Rect::new(area.x, *y, area.w, row_h - 2.0);
            if cur == Some(it.as_str()) {
                p.rbox(r, RADIUS, g.c.pal.on);
            }
            g.row(p, r, Hit::Open(it.clone()));
            let face = if cur == Some(it.as_str()) {
                Face::Semibold
            } else {
                Face::Ui
            };
            p.text(face, 13.0, r.x + 10.0, r.cy(), it, g.c.pal.text, r.w - 20.0);
            *y += row_h;
        }
        *y += 8.0;
    };
    let cur = s.current.clone();
    if !s.prefs.ozel
        && !s.search.text().trim().is_empty()
        && !s.results.is_empty()
        && s.showing_results()
    {
        let items: Vec<String> = s.results.clone();
        let title = tf!("Eşleşmeler ({})", "Matches ({})", items.len());
        // Results open by index so the keyboard selection lines up.
        w::label(p, &g.c, area.x + 8.0, y + 4.0, &title);
        y += 26.0;
        let sel_y: f32 = g
            .anim
            .value("side-sel", y + s.sel as f32 * row_h, w::slide());
        p.rbox(
            Rect::new(area.x, sel_y, area.w, row_h - 2.0),
            RADIUS,
            pal.on,
        );
        for (i, it) in items.iter().enumerate() {
            if y + row_h > area.bottom() {
                break;
            }
            let r = Rect::new(area.x, y, area.w, row_h - 2.0);
            if i != s.sel {
                g.row(p, r, Hit::Result(i));
            } else {
                g.hit(r, Hit::Result(i));
            }
            p.text(
                if i == s.sel { Face::Semibold } else { Face::Ui },
                13.0,
                r.x + 10.0,
                r.cy(),
                it,
                pal.text,
                r.w - 20.0,
            );
            y += row_h;
        }
        return;
    }
    let pinned = s.prefs.pinned.clone();
    if !pinned.is_empty() {
        section(
            p,
            g,
            &mut y,
            tl("Sabitlenen", "Pinned"),
            &pinned,
            cur.as_deref(),
        );
    }
    let hist = recent_items(&s.prefs.history, s.prefs.ozel, 30);
    if !hist.is_empty() {
        w::label(
            p,
            &g.c,
            area.x + 8.0,
            y + 4.0,
            tl("Son bakılanlar", "Recent"),
        );
        y += 26.0;
        for (label, hit) in &hist {
            if y + row_h > area.bottom() {
                break;
            }
            let active = match hit {
                Hit::Open(word) => cur.as_ref() == Some(word),
                Hit::Recent(word, scope) => {
                    cur.as_ref() == Some(word) && *scope == s.other.shown_in
                }
                _ => false,
            };
            let r = Rect::new(area.x, y, area.w, row_h - 2.0);
            if active {
                p.rbox(r, RADIUS, pal.on);
            }
            g.row(p, r, hit.clone());
            p.text(
                if active { Face::Semibold } else { Face::Ui },
                13.0,
                r.x + 10.0,
                r.cy(),
                label,
                pal.text,
                r.w - 20.0,
            );
            y += row_h;
        }
        y += 8.0;
    }
    if pinned.is_empty() && hist.is_empty() {
        p.paragraph(
            Face::Ui,
            12.5,
            area.x + 8.0,
            y + 8.0,
            area.w - 16.0,
            tl(
                "Açtığınız ve sabitlediğiniz sözcükler burada görünür.",
                "Words you open and pin show here.",
            ),
            pal.muted,
        );
    }
}

fn draw_side_tools(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, area: Rect) {
    let pal = g.c.pal;
    p.text(
        Face::Semibold,
        14.0,
        area.x,
        area.y + 8.0,
        tl("Alt yazı için", "For subtitles"),
        pal.text,
        area.w,
    );
    let mut y = area.y + 30.0;
    let Some(cur) = s.current.clone() else { return };
    let found = matches!(s.shown(), Lookup::Found(_));
    let syn = match s.shown() {
        Lookup::Found(es) => synonyms(&s.ix, es),
        _ => Vec::new(),
    };
    let ant = match s.shown() {
        Lookup::Found(es) => antonyms(es, &syn),
        _ => Vec::new(),
    };
    // Synonyms with their letter difference, for a CPS cut; TDK's antonyms below, set apart.
    let rows = syn.len().max(1) as f32;
    let ant_h = if ant.is_empty() {
        0.0
    } else {
        30.0 + ant.len() as f32 * 30.0
    };
    let card_h = 40.0 + rows * 30.0 + 34.0 + ant_h;
    let card = Rect::new(area.x, y, area.w, card_h);
    w::card(p, &g.c, card);
    w::label(
        p,
        &g.c,
        card.x + 12.0,
        card.y + 8.0,
        tl("Anlamlarındaki eş anlamlılar", "Synonyms in its meanings"),
    );
    let mut ry = card.y + 34.0;
    if syn.is_empty() {
        let none = if found {
            tl(
                "TDK bu sözcük için eş anlamlı vermiyor.",
                "TDK lists none for this word.",
            )
        } else {
            tl(
                "Anlamlar henüz indirilmedi.",
                "The meanings are not downloaded yet.",
            )
        };
        p.text(
            Face::Ui,
            12.5,
            card.x + 12.0,
            ry + 12.0,
            none,
            pal.muted,
            card.w - 24.0,
        );
        ry += 30.0;
    }
    for x in &syn {
        let r = Rect::new(card.x + 4.0, ry, card.w - 8.0, 28.0);
        g.row(p, r, Hit::Alt(Box::new(Hit::Open(x.clone()))));
        p.text(Face::Ui, 13.0, r.x + 8.0, r.cy(), x, pal.text, r.w - 80.0);
        let d = letters(x) as i64 - letters(&cur) as i64;
        let (txt, ink) = (
            format!("{} · {d:+}", letters(x)),
            if d < 0 { g.c.success } else { pal.muted },
        );
        p.text_right(Face::Semibold, 12.0, r.right() - 8.0, r.cy(), &txt, ink);
        ry += 30.0;
    }
    if !ant.is_empty() {
        p.fill(
            Rect::new(card.x + 12.0, ry + 2.0, card.w - 24.0, 1.0),
            pal.line,
        );
        w::label(
            p,
            &g.c,
            card.x + 12.0,
            ry + 10.0,
            tl("Karşıt anlamlılar (TDK)", "Antonyms (TDK)"),
        );
        ry += 30.0;
        for x in &ant {
            let r = Rect::new(card.x + 4.0, ry, card.w - 8.0, 28.0);
            g.row(p, r, Hit::Alt(Box::new(Hit::Open(x.clone()))));
            p.text(Face::Ui, 13.0, r.x + 8.0, r.cy(), x, pal.text, r.w - 100.0);
            let d = letters(x) as i64 - letters(&cur) as i64;
            let txt = tf!("karşıt · {} · {d:+}", "opposite · {} · {d:+}", letters(x));
            p.text_right(Face::Ui, 12.0, r.right() - 8.0, r.cy(), &txt, pal.muted);
            ry += 30.0;
        }
    }
    p.paragraph(
        Face::Ui,
        11.5,
        card.x + 12.0,
        ry + 4.0,
        card.w - 24.0,
        tl(
            "Harf sayısı ve açık sözcüğe göre farkı.",
            "Letters, and the change against the open word.",
        ),
        pal.muted,
    );
    y += card_h + 12.0;

    // Other spellings.
    let vars: Vec<String> =
        s.ix.variants(&cur)
            .into_iter()
            .map(str::to_string)
            .collect();
    if !vars.is_empty() {
        let card = Rect::new(area.x, y, area.w, 40.0 + 30.0 * vars.len() as f32);
        w::card(p, &g.c, card);
        w::label(
            p,
            &g.c,
            card.x + 12.0,
            card.y + 8.0,
            tl("TDK'deki öteki yazımlar", "Other spellings in TDK"),
        );
        let mut ry = card.y + 34.0;
        for v in &vars {
            let r = Rect::new(card.x + 4.0, ry, card.w - 8.0, 28.0);
            g.row(p, r, Hit::Open(v.clone()));
            p.text(Face::Ui, 13.0, r.x + 8.0, r.cy(), v, pal.accent, r.w - 16.0);
            ry += 30.0;
        }
        y += card.h + 12.0;
    }
    // Copy buttons.
    let b = Rect::new(area.x, y, area.w, 32.0);
    g.btn(
        p,
        b,
        &tf!(
            "Kopyala: \u{201c}{cur}\u{201d}",
            "Copy \u{201c}{cur}\u{201d}"
        ),
        Hit::Alt(Box::new(Hit::CopyHead)),
        false,
    );
}

/// The open entry. Returns the height used.
fn draw_entry(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, area: Rect, big: bool) -> f32 {
    let pal = g.c.pal;
    let x = area.x;
    let wid = area.w;
    let Some(cur) = s.current.clone() else {
        let y = area.y + 30.0;
        p.text(
            Face::Semibold,
            18.0,
            x,
            y,
            tl("Sözcük arayın", "Look up a word"),
            pal.text,
            wid,
        );
        p.paragraph(
            Face::Ui,
            13.0,
            x,
            y + 22.0,
            wid,
            tl("Güncel Türkçe Sözlük'ün 97.483 maddesinin tümünde aramak için yazın. Yazım farkları da bulunur: kağıt yazınca kâğıt çıkar.", "Type to search all 97,483 headwords of the Güncel Türkçe Sözlük. Spelling variants are found too: kağıt finds kâğıt."),
            pal.muted,
        );
        return 120.0;
    };
    let mut y = area.y;
    let size = if big { 30.0 } else { 24.0 };
    let hw = p.text(
        Face::Semibold,
        size,
        x,
        y + size * 0.6,
        &cur,
        pal.text,
        wid - 90.0,
    );
    let pron = match s.shown() {
        Lookup::Found(es) => es
            .first()
            .map(|e| e.pronunciation.clone())
            .unwrap_or_default(),
        _ => String::new(),
    };
    let mut after = x + hw;
    // The ending, as TDK's site writes it: "sanmak, -ır". With several entries each label has
    // its own.
    let suffix = match s.shown() {
        Lookup::Found(es) if es.len() == 1 => es[0].shown_suffix(),
        _ => String::new(),
    };
    if !suffix.is_empty() {
        after += p.text(
            Face::Ui,
            size * 0.7,
            after,
            y + size * 0.6,
            &format!(", {suffix}"),
            pal.muted,
            (x + wid - 70.0 - after).clamp(0.0, 120.0),
        );
    }
    if !pron.is_empty() {
        after += 10.0
            + p.text(
                Face::Ui,
                13.5,
                after + 10.0,
                y + size * 0.66,
                &pron,
                pal.muted,
                160.0,
            );
    }
    let pin = Rect::new(x + wid - 30.0, y + size * 0.6 - 15.0, 30.0, 30.0);
    let copy = Rect::new(pin.x - 34.0, pin.y, 30.0, 30.0);
    g.icon_btn(p, copy, glyph::COPY, Hit::CopyHead, false);
    let pinned = s.prefs.is_pinned(&cur);
    g.icon_btn(p, pin, STAR, Hit::PinHead, pinned);
    // The pronunciation, beside the headword; with several entries each has its own, by its name.
    if let Lookup::Found(es) = s.shown()
        && let [e] = es.as_slice()
        && s.has_audio(e)
    {
        let r = Rect::new((after + 6.0).min(copy.x - 34.0), pin.y, 30.0, 30.0);
        g.icon_btn(p, r, glyph::SPEAKER, Hit::GtsAudio(0), false);
    }
    y += size * 1.2 + 6.0;

    // Meta: word types, meanings, letters.
    let mut meta: Vec<String> = Vec::new();
    if let Lookup::Found(es) = s.shown() {
        let tags = word_types(es);
        if !tags.is_empty() {
            meta.push(tags.join(", "));
        }
        let n: usize = es.iter().map(|e| e.meanings.len()).sum();
        meta.push(if !en() {
            format!("{n} anlam")
        } else if n == 1 {
            "1 meaning".into()
        } else {
            format!("{n} meanings")
        });
        // TDK's syllables and phonemic form, when it has them (`/gts-yeni`).
        if let Some(e) = es.first() {
            if !e.syllables.is_empty() {
                meta.push(e.syllables.clone());
            }
            if !e.phonemic.is_empty() {
                meta.push(format!("/{}/", e.phonemic.trim_matches('/')));
            }
        }
    }
    let only_other = s.prefs.ozel
        && s.other.shown_in == crate::ozel::Scope::All
        && matches!(s.shown(), Lookup::NotFound)
        && s.other.rows.iter().any(|r| r.count() > 0);
    if only_other {
        meta.push(
            tl(
                "Güncel Türkçe Sözlük'te yok",
                "Not in the Contemporary Turkish Dictionary",
            )
            .into(),
        );
    } else {
        meta.push(tf!("{} harf", "{} letters", letters(&cur)));
    }
    p.text(
        Face::Ui,
        12.0,
        x,
        y + 8.0,
        &meta.join(" · "),
        pal.muted,
        wid,
    );
    y += 26.0;

    if only_other {
        y += w::infobar(
            p,
            &g.c,
            x,
            y,
            wid,
            glyph::INFO,
            pal.warn,
            g.c.warn_card,
            g.c.warn_line,
            tl(
                "Bu söz Güncel Türkçe Sözlük'te yok. Aşağıdakiler TDK'nin öbür sözlüklerinden.",
                "This word is not in the Contemporary Turkish Dictionary. The entries below are from TDK's other dictionaries.",
            ),
        );
        return y - area.y;
    }

    // An entry TDK no longer has is shown as it was, under this notice.
    if let Some(r) = &s.removed {
        y += w::infobar(
            p,
            &g.c,
            x,
            y,
            wid,
            glyph::WARN,
            pal.warn,
            g.c.warn_card,
            g.c.warn_line,
            &r.notice(),
        ) + 14.0;
    }

    // Other spellings, as an InfoBar (compact; the full window has them in the side pane).
    let vars: Vec<String> =
        s.ix.variants(&cur)
            .into_iter()
            .map(str::to_string)
            .collect();
    // The old-spelling bar below already says as much of the same word.
    let told = s
        .old_spelling
        .as_ref()
        .is_some_and(|o| vars.first() == Some(&o.new));
    if !vars.is_empty() && !big && !told {
        let v = &vars[0];
        let how = if v.contains(' ') != cur.contains(' ') {
            if v.contains(' ') {
                tl("Ayrı yazılışı da var", "Also written apart")
            } else {
                tl("Bitişik yazılışı da var", "Also written together")
            }
        } else {
            tl("TDK'de ayrıca", "Also in TDK")
        };
        let extra = match s.store.lookup(v) {
            Lookup::Found(es) => es
                .first()
                .and_then(|e| {
                    e.meanings
                        .first()
                        .map(|m| format!(" ({}) \u{201c}{}\u{201d}", e.first_tag(m), m.text))
                })
                .unwrap_or_default()
                .replace(" () ", " "),
            _ => String::new(),
        };
        let text = format!("{how}: {v}{extra}");
        let h = w::infobar(
            p,
            &g.c,
            x,
            y,
            wid - 52.0,
            glyph::INFO,
            pal.accent,
            g.c.info_bg,
            g.c.info_line,
            &text,
        );
        let open = Rect::new(x + wid - 48.0, y, 48.0, h);
        g.row(p, open, Hit::Open(v.clone()));
        p.text_center(Face::Ui, 12.5, open, tl("Aç", "Open"), pal.accent);
        y += h + 14.0;
    }

    // A spelling TDK no longer has: where it went.
    if let Some(old) = &s.old_spelling {
        let h = w::infobar(
            p,
            &g.c,
            x,
            y,
            wid - 52.0,
            glyph::INFO,
            pal.accent,
            g.c.info_bg,
            g.c.info_line,
            &old.text(),
        );
        let open = Rect::new(x + wid - 48.0, y, 48.0, h);
        g.row(p, open, Hit::Open(old.new.clone()));
        p.text_center(Face::Ui, 12.5, open, tl("Aç", "Open"), pal.accent);
        y += h + 10.0;
    }

    match s.shown().clone() {
        Lookup::Found(es) => {
            let many = es.len() > 1;
            for (ei, e) in es.iter().enumerate() {
                if many {
                    let label = match e.shown_suffix() {
                        t if t.is_empty() => format!("{} {}", e.headword, ei + 1),
                        t => format!("{} {}, {t}", e.headword, ei + 1),
                    };
                    let lw = p.text(Face::Semibold, 12.0, x, y + 8.0, &label, g.c.tag, wid);
                    if s.has_audio(e) {
                        let r = Rect::new(x + lw + 4.0, y - 3.0, 30.0, 24.0);
                        g.icon_btn(p, r, glyph::SPEAKER, Hit::GtsAudio(ei), false);
                    }
                    y += 22.0;
                }
                for (mi, m) in e.meanings.iter().enumerate() {
                    // Meanings sit under their word type (`/gts-yeni` groups them).
                    let kind = e.shown_tag(&m.kind);
                    if !m.kind.is_empty() && (mi == 0 || e.meanings[mi - 1].kind != m.kind) {
                        p.text(Face::Semibold, 12.5, x, y + 8.0, kind, g.c.tag, wid);
                        y += 24.0;
                    }
                    let n = Rect::new(x, y, 22.0, 22.0);
                    let first = ei == 0 && mi == 0;
                    p.rbox(n, 11.0, if first { pal.accent } else { pal.hover });
                    p.text_center(
                        Face::Semibold,
                        11.5,
                        n,
                        &(mi + 1).to_string(),
                        if first { pal.on_accent } else { pal.text },
                    );
                    let tx = x + 34.0;
                    let tw = wid - 34.0;
                    let mut my = y;
                    // The word type is the group's heading, not repeated on each meaning.
                    let tags: Vec<&str> = e
                        .tags(m)
                        .into_iter()
                        .filter(|t| m.kind.is_empty() || *t != kind)
                        .collect();
                    if !tags.is_empty() {
                        p.text(Face::Ui, 12.0, tx, my + 8.0, &tags.join(", "), g.c.tag, tw);
                        my += 18.0;
                    }
                    // A redirect (► x) opens its target.
                    if let Some(rest) = m.text.strip_prefix('►') {
                        let targets = redirect_targets(m, rest);
                        let mut bx = tx;
                        for target in targets {
                            let label = format!("→ {target}");
                            let tw2 = p.measure(Face::Ui, 14.0, &label);
                            if bx > tx && bx + tw2 > tx + tw {
                                bx = tx;
                                my += 26.0;
                            }
                            let r = Rect::new(bx - 4.0, my, tw2 + 8.0, 24.0);
                            g.row(p, r, Hit::Open(target));
                            p.text(Face::Ui, 14.0, bx, my + 12.0, &label, pal.accent, tw);
                            bx += tw2 + 14.0;
                        }
                        my += 26.0;
                    } else {
                        my +=
                            p.paragraph(Face::Ui, 14.0, tx, my + 2.0, tw, &m.text, pal.text) + 4.0;
                    }
                    if let Some((ex, author)) = &m.example {
                        let t = match author {
                            Some(a) => format!("\u{201c}{ex}\u{201d} — {a}"),
                            None => format!("\u{201c}{ex}\u{201d}"),
                        };
                        my += p.paragraph(Face::Ui, 12.5, tx, my + 2.0, tw, &t, pal.muted) + 4.0;
                    }
                    // TDK's own synonyms and antonyms of this meaning.
                    for (label, list) in [
                        (tl("Eş anlamlı", "Synonyms"), &m.synonyms),
                        (tl("Karşıt anlamlı", "Antonyms"), &m.antonyms),
                    ] {
                        if !list.is_empty() {
                            let t = format!("{label}: {}", list.join(", "));
                            my +=
                                p.paragraph(Face::Ui, 12.5, tx, my + 2.0, tw, &t, pal.muted) + 4.0;
                        }
                    }
                    y = my.max(y + 24.0) + 12.0;
                }
                if !e.origin.is_empty() {
                    p.text(
                        Face::Ui,
                        12.0,
                        x,
                        y + 8.0,
                        &tf!("Köken: {}", "Origin: {}", e.origin),
                        pal.muted,
                        wid,
                    );
                    y += 26.0;
                }
                if !e.compounds.is_empty() {
                    p.fill(Rect::new(x, y, wid, 1.0), pal.line);
                    y += 12.0;
                    w::label(p, &g.c, x, y, tl("Birleşik sözcükler", "Compounds"));
                    y += 22.0;
                    let comp: Vec<String> = e.compounds.iter().take(40).cloned().collect();
                    y += g.chips(p, x, y, wid, &comp, &format!("comp{ei}"), true) + 14.0;
                }
                if !e.idioms.is_empty() {
                    w::label(
                        p,
                        &g.c,
                        x,
                        y,
                        tl("Atasözleri ve deyimler", "Idioms and sayings"),
                    );
                    y += 24.0;
                    for id in e.idioms.iter().take(30) {
                        let r = Rect::new(x - 6.0, y, wid + 6.0, 26.0);
                        if s.ix.contains(id) {
                            g.row(p, r, Hit::Open(id.clone()));
                        }
                        p.text(
                            Face::Ui,
                            13.0,
                            x,
                            r.cy(),
                            id,
                            if s.ix.contains(id) {
                                pal.accent
                            } else {
                                pal.text
                            },
                            wid,
                        );
                        y += 27.0;
                    }
                    y += 8.0;
                }
            }
        }
        Lookup::NotFound | Lookup::Missing if s.prefs.ozel && s.other.has_matches() => {
            // Only the other dictionaries know the word: say so, and let their rows speak.
            y += w::infobar(
                p,
                &g.c,
                x,
                y,
                wid,
                glyph::INFO,
                pal.accent,
                g.c.info_bg,
                g.c.info_line,
                only_in_others(),
            ) + 10.0;
            if matches!(s.shown(), Lookup::Missing) && s.prefs.live {
                y += quiet_live_line(s, g, p, x, y, wid);
            }
        }
        Lookup::NotFound => {
            y += w::infobar(
                p,
                &g.c,
                x,
                y,
                wid,
                glyph::INFO,
                pal.muted,
                g.c.card,
                pal.line,
                tl(
                    "TDK'de tam bu biçimde bir madde yok. Kökünü ya da başka bir yazımı deneyin.",
                    "TDK has no entry under this exact form. Try the stem, or another spelling.",
                ),
            );
        }
        Lookup::Missing => {
            let pending = s.live_pending.contains(&cur);
            let (glyph_, text) = if !s.prefs.live {
                (glyph::INFO, tl("Bu madde henüz indirilmedi; sozluk.gov.tr'ye sorma kapalı (Ayarlar sekmesi).", "This entry is not downloaded yet, and asking sozluk.gov.tr is off (Settings tab).").to_string())
            } else if pending {
                (
                    glyph::GLOBE,
                    tl("sozluk.gov.tr'ye soruluyor…", "Asking sozluk.gov.tr…").to_string(),
                )
            } else if s.live_error.is_some() {
                (glyph::WARN, live_unreachable().to_string())
            } else {
                (
                    glyph::GLOBE,
                    tl("Henüz indirilmedi.", "Not downloaded yet.").to_string(),
                )
            };
            let h = w::infobar(
                p,
                &g.c,
                x,
                y,
                wid,
                glyph_,
                if s.live_error.is_some() {
                    pal.warn
                } else {
                    pal.accent
                },
                if s.live_error.is_some() {
                    g.c.warn_card
                } else {
                    g.c.info_bg
                },
                if s.live_error.is_some() {
                    g.c.warn_line
                } else {
                    g.c.info_line
                },
                &text,
            );
            y += h + 10.0;
            if pending {
                // A soft pulse while the request is out.
                let ph = mdshared_ui::anim::Periodic::new(std::time::Duration::from_millis(1100))
                    .ping_pong()
                    .phase(g.anim, "live-pulse");
                for k in 0..3 {
                    let a = (ph * 3.0 - k as f32).clamp(0.0, 1.0);
                    p.rbox_a(
                        Rect::new(x + 8.0 + k as f32 * 14.0, y, 8.0, 8.0),
                        4.0,
                        pal.accent,
                        0.25 + 0.75 * a,
                    );
                }
                y += 18.0;
            } else if s.live_error.is_some() {
                let b = Rect::new(x, y, 90.0, 30.0);
                g.btn(p, b, tl("Yeniden dene", "Try again"), Hit::Retry, false);
                let more = Rect::new(b.right() + 12.0, y + 4.0, 70.0, 22.0);
                detail_link(g, p, more);
                y += 40.0;
                if s.live_detail
                    && let Some(e) = &s.live_error
                {
                    y += p.paragraph(Face::Ui, 11.5, x, y, wid, e, pal.muted) + 8.0;
                }
            }
        }
    }
    y - area.y
}

fn detail_link(g: &mut Pg<'_>, p: &mut Painter, r: Rect) {
    mdshared_ui::link::draw_link(
        p,
        &g.c.pal,
        r,
        tl("Ayrıntı", "Detail"),
        mdshared_ui::link::Look {
            hovered: g.hovered(&Hit::LiveDetail),
            pressed: g.pressed(&Hit::LiveDetail),
            ..Default::default()
        },
    );
    g.hit(r, Hit::LiveDetail);
}

fn only_in_others() -> &'static str {
    tl(
        "Bu söz Güncel Türkçe Sözlük'te yok. Aşağıdakiler TDK'nin öbür sözlüklerinden.",
        "This word is not in the Güncel Türkçe Sözlük. The entries below are from TDK's other dictionaries.",
    )
}

fn live_unreachable() -> &'static str {
    tl(
        "TDK'ye şu an ulaşılamıyor.",
        "TDK cannot be reached right now.",
    )
}

/// One quiet line (no box) about the live lookup of a word that the other dictionaries answer:
/// it is being asked, or it failed, with the button to try again.
fn quiet_live_line(s: &Sozluk, g: &mut Pg<'_>, p: &mut Painter, x: f32, y: f32, wid: f32) -> f32 {
    let pal = g.c.pal;
    let Some(cur) = &s.current else { return 0.0 };
    if s.live_pending.contains(cur) {
        p.text(
            Face::Ui,
            12.5,
            x,
            y + 13.0,
            tl("sozluk.gov.tr'ye soruluyor…", "Asking sozluk.gov.tr…"),
            pal.muted,
            wid,
        );
        return 30.0;
    }
    if s.live_error.is_none() {
        return 0.0;
    }
    let tw = p.text(
        Face::Ui,
        12.5,
        x,
        y + 13.0,
        live_unreachable(),
        pal.muted,
        wid,
    );
    let b = Rect::new(x + tw + 12.0, y, 90.0, 26.0);
    g.btn(p, b, tl("Yeniden dene", "Try again"), Hit::Retry, false);
    let more = Rect::new(b.right() + 12.0, y + 2.0, 70.0, 22.0);
    detail_link(g, p, more);
    let mut h = 34.0;
    if s.live_detail
        && let Some(e) = &s.live_error
    {
        h += p.paragraph(Face::Ui, 11.5, x, y + h, wid, e, pal.muted) + 8.0;
    }
    h
}

/// How the entry used to read: a quiet box of one-line notes at the foot of the page, with a
/// hairline border and muted ink. A reworded line is clickable: it opens the older wording under
/// it, a quiet row for each meaning. Returns the height used (0 when there is nothing to say).
fn draw_notes(s: &Sozluk, g: &mut Pg<'_>, p: &mut Painter, x: f32, y: f32, wid: f32) -> f32 {
    if s.notes.is_empty() {
        return 0.0;
    }
    const SIZE: f32 = 12.0;
    const OLD_SIZE: f32 = 11.0;
    const PAD: f32 = 12.0;
    const INDENT: f32 = 14.0;
    const HEAD: f32 = 24.0;
    let pal = g.c.pal;
    let text_x = x + PAD + INDENT;
    let tw = wid - 2.0 * PAD - INDENT;
    let clickable: Vec<bool> = s.notes.iter().map(|n| !n.old_rows().is_empty()).collect();
    // A reworded line ends with a no-break space and an em space, which keep the last word and
    // the room for the chevron together: the chevron is drawn in that room, after the last word.
    let texts: Vec<String> = s
        .notes
        .iter()
        .zip(&clickable)
        .map(|(n, c)| {
            if *c {
                format!("{}\u{a0}\u{2003}", n.text())
            } else {
                n.text()
            }
        })
        .collect();
    // What each line shows when it is open: rows of the older wording, as a block.
    let row_w = tw - 12.0;
    let rows: Vec<Vec<(String, f32)>> = s
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if !s.notes_open.contains(&i) {
                return Vec::new();
            }
            n.old_rows()
                .into_iter()
                .map(|t| {
                    let rh = p.paragraph_height(Face::Ui, OLD_SIZE, row_w, &t).max(14.0);
                    (t, rh)
                })
                .collect()
        })
        .collect();
    // Between the rows 3 px; 3 above the first and 4 of air after the last.
    let blocks: Vec<f32> = rows
        .iter()
        .map(|r| {
            if r.is_empty() {
                0.0
            } else {
                r.iter().map(|x| x.1).sum::<f32>() + 3.0 * (r.len() - 1) as f32 + 3.0 + 4.0
            }
        })
        .collect();
    let line_hs: Vec<f32> = texts
        .iter()
        .map(|t| p.paragraph_height(Face::Ui, SIZE, tw, t).max(16.0))
        .collect();
    let heights: Vec<f32> = line_hs
        .iter()
        .zip(&blocks)
        .map(|(l, b)| l + 4.0 + b)
        .collect();
    let top = y + 8.0;
    let h = PAD + HEAD + heights.iter().sum::<f32>() + PAD - 4.0;
    p.frame(Rect::new(x, top, wid, h), RADIUS, pal.page, pal.line);
    p.icon(
        glyph::RECENT,
        13.0,
        x + PAD + 6.0,
        top + PAD + 6.0,
        pal.muted,
    );
    p.text(
        Face::Semibold,
        SIZE,
        x + PAD + 20.0,
        top + PAD + 6.0,
        tl("Değişiklikler", "Changes"),
        pal.muted,
        wid - 2.0 * PAD - 20.0,
    );
    let mut ny = top + PAD + HEAD;
    for (i, t) in texts.iter().enumerate() {
        let line_h = line_hs[i];
        let mut ink = pal.muted;
        if clickable[i] {
            // Hovered: a faint rounded fill behind the sentence (as wide as its widest row, to the
            // end of the chevron) and the text a step stronger; the hand cursor comes with the
            // hit, which is the same rectangle. Nothing changes in height.
            let hov = w::hover_t(g.anim, ("note-hover", i), g.hovered(&Hit::Note(i)));
            ink = mix(pal.muted, pal.text, hov);
            let lines = p.paragraph_lines(Face::Ui, SIZE, tw, t, ink);
            let widest = lines
                .iter()
                .filter_map(|l| l.stops.last().copied())
                .fold(0.0_f32, f32::max);
            let hit = Rect::new(text_x - 4.0, ny, widest + 8.0, line_h + 4.0);
            g.hit(hit, Hit::Note(i));
            p.rbox_a(hit, 5.0, pal.hover, 0.5 * hov);
            let open = g.anim.value(
                ("note-open", i),
                if s.notes_open.contains(&i) {
                    1.0_f32
                } else {
                    0.0
                },
                glyph::DISCLOSURE_MOTION,
            );
            // After the last word, on its row.
            if let Some(last) = lines.last() {
                let cx = text_x + last.stops.last().copied().unwrap_or(0.0) - 6.0;
                let cy = ny + 2.0 + last.y + last.height / 2.0;
                glyph::draw_disclosure(p, cx, cy, 11.0, open, pal.muted);
            }
        }
        p.text(
            Face::Ui,
            SIZE,
            x + PAD + 4.0,
            ny + 8.0,
            "\u{2022}",
            pal.muted,
            10.0,
        );
        p.paragraph(Face::Ui, SIZE, text_x, ny + 2.0, tw, t, ink);
        // Open: the older wording under the line, behind a hairline like a quotation.
        let mut ry = ny + 2.0 + line_h + 3.0;
        let block_top = ry;
        for (r, rh) in &rows[i] {
            p.paragraph(Face::Ui, OLD_SIZE, text_x + 12.0, ry, row_w, r, pal.muted);
            ry += rh + 3.0;
        }
        if !rows[i].is_empty() {
            p.fill(
                Rect::new(text_x + 4.0, block_top, 1.0, ry - 3.0 - block_top),
                pal.line,
            );
        }
        ny += heights[i];
    }
    h + 8.0
}

// ---- Check ------------------------------------------------------------------------------------

fn draw_check(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, page: Rect) -> f32 {
    let pal = g.c.pal;
    let x = page.x + 12.0;
    let wid = page.w - 24.0;
    let mut y = page.y + 12.0;

    // The field and Paste.
    let paste_w = 80.0;
    let field = Rect::new(x, y, wid - paste_w - 8.0, 34.0);
    p.frame(field, RADIUS, pal.field, pal.line);
    let check_focus = s.focus == Some(Field::Check);
    let ft = w::hover_t(g.anim, "check-focus", check_focus);
    let grow = (field.w - 2.0) * ft;
    p.fill(
        Rect::new(
            field.x + 1.0 + (field.w - 2.0 - grow) / 2.0,
            field.bottom() - 2.0,
            grow,
            2.0,
        ),
        pal.accent,
    );
    let inner = Rect::new(field.x + 10.0, field.y + 4.0, field.w - 40.0, field.h - 8.0);
    s.check_area = g.screen_rect(inner);
    let colors = FieldColors {
        text: pal.text,
        placeholder: pal.muted,
        selection: pal.selection,
        caret: pal.text,
    };
    s.check_field.draw_blinking(
        p,
        g.anim,
        "check",
        s.blink,
        inner,
        Face::Ui,
        14.0,
        &colors,
        tl(
            "Bir satır yazın, yapıştırın ya da .srt bırakın",
            "Type a line, paste, or drop an .srt",
        ),
        check_focus,
    );
    let frame = Rect::new(field.x, field.y, field.w - 30.0, field.h);
    s.check_frame = g.screen_rect(frame);
    g.hit(frame, Hit::CheckField);
    if !s.check_text.is_empty() {
        g.icon_btn(
            p,
            Rect::new(field.right() - 31.0, field.y + 3.0, 28.0, 28.0),
            glyph::CLOSE,
            Hit::CheckClear,
            false,
        );
    }
    g.btn(
        p,
        Rect::new(field.right() + 8.0, y, paste_w, 34.0),
        tl("Yapıştır", "Paste"),
        Hit::CheckPaste,
        false,
    );
    y += 46.0;

    // Watch the clipboard.
    let tr = Rect::new(x, y, 38.0, 20.0);
    w::toggle(p, g.anim, &g.c, tr, s.prefs.watch_clipboard, "watch");
    p.text(
        Face::Ui,
        12.5,
        x + 48.0,
        tr.cy(),
        tl("Kopyaladığımı denetle", "Check what I copy"),
        pal.text,
        wid,
    );
    g.hit(Rect::new(x, y - 4.0, 180.0, 28.0), Hit::CheckWatch);
    let lines = s.check_text.lines().count();
    let words = s.check_tokens.len();
    if words > 0 {
        p.text_right(
            Face::Ui,
            12.0,
            x + wid,
            tr.cy(),
            &if en() {
                format!(
                    "{lines} {} · {words} {}",
                    if lines == 1 { "line" } else { "lines" },
                    if words == 1 { "word" } else { "words" }
                )
            } else {
                format!("{lines} satır · {words} sözcük")
            },
            pal.muted,
        );
    }
    y += 32.0;

    if s.check_text.trim().is_empty() {
        let h = w::infobar(
            p,
            &g.c,
            x,
            y,
            wid,
            glyph::INFO,
            pal.accent,
            g.c.info_bg,
            g.c.info_line,
            tl(
                "Her sözcük TDK'de, köküyle de aranır: kâğıdı yazınca kâğıt bulunur. Yazım farkları tek tıkla düzeltilir; hala / hâlâ gibi ikisi de sözlükte olan çiftler, iki anlamıyla birlikte size bırakılır.",
                "Every word is looked up in TDK, by its stem too: kâğıdı finds kâğıt. Spelling differences are fixed in one click; pairs such as hala / hâlâ are left for you, with both meanings.",
            ),
        );
        return y + h - page.y + 12.0;
    }

    // The text, words marked.
    let tw = wid - 28.0;
    let start_y = y;
    let mut ty = y + 14.0;
    let line_h = 28.0;
    let mut tx = x + 14.0;
    let text = s.check_text.clone();
    let toks = s.check_tokens.clone();
    let mut at = 0usize;
    let mut pieces: Vec<(String, Option<usize>)> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if t.start > at {
            pieces.push((text[at..t.start].to_string(), None));
        }
        pieces.push((t.word.clone(), Some(i)));
        at = t.end;
    }
    if at < text.len() {
        pieces.push((text[at..].to_string(), None));
    }
    // Draw the card first, then the words over it: the height is measured in a first pass.
    let measure_pass = |p: &mut Painter| -> f32 {
        let (mut mx, mut my) = (x + 14.0, y + 14.0);
        for (piece, _) in &pieces {
            for (li, part) in piece.split('\n').enumerate() {
                if li > 0 {
                    mx = x + 14.0;
                    my += line_h;
                }
                for word in part.split_inclusive(' ') {
                    let ww = p.measure(Face::Ui, 15.0, word);
                    if mx + ww > x + 14.0 + tw && mx > x + 14.0 {
                        mx = x + 14.0;
                        my += line_h;
                    }
                    mx += ww;
                }
            }
        }
        my + line_h - y + 6.0
    };
    let card_h = measure_pass(p);
    p.frame(
        Rect::new(x, start_y, wid, card_h),
        RADIUS,
        pal.field,
        pal.line,
    );
    for (piece, tok) in &pieces {
        let kind = tok.map(|i| toks[i].kind.clone());
        let kept = tok.is_some_and(|i| s.kept.contains(&lower(&toks[i].word)));
        for (li, part) in piece.split('\n').enumerate() {
            if li > 0 {
                tx = x + 14.0;
                ty += line_h;
            }
            for word in part.split_inclusive(' ') {
                let ww = p.measure(Face::Ui, 15.0, word);
                if tx + ww > x + 14.0 + tw && tx > x + 14.0 {
                    tx = x + 14.0;
                    ty += line_h;
                }
                let (ink, bg) = match (&kind, kept) {
                    (Some(Kind::Spelling { .. }), false) => (pal.warn, Some(g.c.warn_card)),
                    (Some(Kind::Pair { .. }), false) => (pal.accent, Some(g.c.info_bg)),
                    (Some(Kind::Name), _) => (pal.muted, None),
                    (Some(Kind::Unknown), _) => (pal.text, None),
                    _ => (pal.text, None),
                };
                let cy = ty + line_h / 2.0;
                if let Some(bg) = bg {
                    let r = Rect::new(
                        tx - 2.0,
                        cy - 11.0,
                        p.measure(Face::Ui, 15.0, word.trim_end()) + 4.0,
                        22.0,
                    );
                    p.rbox(r, 4.0, bg);
                    p.fill(Rect::new(r.x + 2.0, r.bottom() - 2.0, r.w - 4.0, 1.5), ink);
                }
                if matches!(kind, Some(Kind::Unknown)) {
                    // Dotted underline: not found.
                    let uw = p.measure(Face::Ui, 15.0, word.trim_end());
                    let mut ux = tx;
                    while ux < tx + uw {
                        p.fill(Rect::new(ux, cy + 9.0, 2.0, 1.0), pal.faint);
                        ux += 4.0;
                    }
                }
                p.text(Face::Ui, 15.0, tx, cy, word, ink, f32::INFINITY);
                tx += ww;
            }
        }
    }
    y = start_y + card_h + 14.0;

    // Findings.
    let findings = s.findings();
    let fixable = findings
        .iter()
        .filter(|&&i| matches!(toks[i].kind, Kind::Spelling { .. }))
        .count();
    let head = match findings.len() {
        0 => tl("Düzeltilecek bir şey yok", "Nothing to fix").to_string(),
        1 => tl("1 bulgu", "1 finding").to_string(),
        n => tf!("{n} bulgu", "{n} findings"),
    };
    p.text(Face::Semibold, 14.0, x, y + 15.0, &head, pal.text, wid);
    if fixable > 0 {
        let label = tf!("Düzelt ({fixable}) ve kopyala", "Fix {fixable} and copy");
        let bw = w::text_button_w(p, &label);
        g.btn(
            p,
            Rect::new(x + wid - bw, y, bw, 30.0),
            &label,
            Hit::CheckFixAll,
            true,
        );
    }
    y += 42.0;
    for &i in &findings {
        let t = &toks[i];
        match &t.kind {
            Kind::Spelling { fix, why } => {
                let r = Rect::new(x, y, wid, 40.0);
                p.frame(r, RADIUS, g.c.card, pal.line);
                p.rbox(Rect::new(r.x + 12.0, r.cy() - 4.0, 8.0, 8.0), 2.0, pal.warn);
                let ow = p.text(
                    Face::Ui,
                    13.5,
                    r.x + 30.0,
                    r.cy(),
                    &t.word,
                    pal.muted,
                    160.0,
                );
                p.fill(Rect::new(r.x + 30.0, r.cy(), ow, 1.0), pal.muted);
                let aw = p.text(
                    Face::Ui,
                    13.5,
                    r.x + 36.0 + ow,
                    r.cy(),
                    "→",
                    pal.muted,
                    20.0,
                );
                let fw = p.text(
                    Face::Semibold,
                    13.5,
                    r.x + 42.0 + ow + aw,
                    r.cy(),
                    fix,
                    pal.text,
                    180.0,
                );
                let note_x = r.x + 52.0 + ow + aw + fw;
                let bw = 54.0;
                if note_x + 80.0 < r.right() - bw - 8.0 {
                    p.text(
                        Face::Ui,
                        11.5,
                        note_x,
                        r.cy(),
                        why_text(why),
                        pal.muted,
                        r.right() - bw - 16.0 - note_x,
                    );
                }
                g.btn(
                    p,
                    Rect::new(r.right() - bw - 6.0, r.y + 6.0, bw, 28.0),
                    tl("Düzelt", "Fix"),
                    Hit::Apply(t.fix(fix)),
                    false,
                );
                y += 46.0;
            }
            Kind::Pair { other } => {
                let base = |w: &str| -> String {
                    // The stem's meaning when the word is inflected.
                    let l = lower(w);
                    let stem = (2..=l.chars().count())
                        .rev()
                        .map(|n| l.chars().take(n).collect::<String>())
                        .find(|st| s.ix.contains(st));
                    stem.unwrap_or(l)
                };
                let mean = |w: &str| -> String {
                    let b = base(w);
                    let head =
                        s.ix.exact(&b)
                            .first()
                            .map(|x| x.to_string())
                            .unwrap_or(b.clone());
                    match s.store.lookup(&head) {
                        Lookup::Found(es) => es
                            .first()
                            .and_then(|e| e.meanings.first().map(|m| (e, m)))
                            .map(|(e, m)| format!("{} {}: {}", head, e.first_tag(m), m.text))
                            .unwrap_or(head),
                        _ => tf!(
                            "{head}: anlamı henüz indirilmedi",
                            "{head}: meaning not downloaded yet"
                        ),
                    }
                };
                let m1 = mean(&t.word);
                let m2 = mean(other);
                let tw2 = wid - 24.0;
                let h1 = p.paragraph_height(Face::Ui, 12.5, tw2, &m1);
                let h2 = p.paragraph_height(Face::Ui, 12.5, tw2, &m2);
                let r = Rect::new(x, y, wid, 44.0 + h1 + h2 + 44.0);
                p.frame(r, RADIUS, g.c.card, g.c.info_line);
                p.rbox(Rect::new(r.x + 12.0, r.y + 16.0, 8.0, 8.0), 2.0, pal.accent);
                p.text(
                    Face::Semibold,
                    13.5,
                    r.x + 30.0,
                    r.y + 20.0,
                    &if en() {
                        format!("{} or {}?", t.word, other)
                    } else {
                        format!(
                            "{} {}, {} {}?",
                            t.word,
                            crate::lang::mi(&t.word),
                            other,
                            crate::lang::mi(other)
                        )
                    },
                    pal.text,
                    r.w - 40.0,
                );
                let mut my = r.y + 38.0;
                my += p.paragraph(Face::Ui, 12.5, r.x + 12.0, my, tw2, &m1, pal.muted) + 2.0;
                my += p.paragraph(Face::Ui, 12.5, r.x + 12.0, my, tw2, &m2, pal.muted) + 8.0;
                let keep_w = w::text_button_w(p, tl("Böyle kalsın", "Keep"));
                g.btn(
                    p,
                    Rect::new(r.x + 12.0, my, keep_w, 28.0),
                    tl("Böyle kalsın", "Keep"),
                    Hit::Keep(t.word.clone()),
                    false,
                );
                let use_l = tf!("Bunu yaz: {other}", "Use {other}");
                let uw = w::text_button_w(p, &use_l);
                g.btn(
                    p,
                    Rect::new(r.x + 20.0 + keep_w, my, uw, 28.0),
                    &use_l,
                    Hit::Apply(t.fix(other)),
                    true,
                );
                y += r.h + 6.0;
            }
            _ => {}
        }
    }
    // Words not found, and names, as chips.
    let unknown: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for t in &toks {
            if t.kind == Kind::Unknown && !v.contains(&t.word) {
                v.push(t.word.clone());
            }
        }
        v
    };
    if !unknown.is_empty() {
        y += 6.0;
        w::label(
            p,
            &g.c,
            x,
            y,
            tl(
                "Bulunamadı (kökü de bulunamadı)",
                "Not found (and no stem found)",
            ),
        );
        y += 22.0;
        let hov = unknown
            .iter()
            .position(|u| g.hovered(&Hit::Ignore(u.clone())));
        let (rects, h) = w::chip_rows(p, g.anim, &g.c, x, y, wid, &unknown, hov, "unknown");
        for (r, u) in rects.into_iter().zip(&unknown) {
            g.hit(r, Hit::Ignore(u.clone()));
        }
        y += h + 6.0;
        p.text(
            Face::Ui,
            11.5,
            x,
            y + 8.0,
            tl(
                "Tıkladığınız sözcük bundan sonra özel ad sayılır.",
                "Click one to take it as a name from now on.",
            ),
            pal.muted,
            wid,
        );
        y += 22.0;
    }
    let names: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for t in &toks {
            if t.kind == Kind::Name && !v.contains(&t.word) {
                v.push(t.word.clone());
            }
        }
        v
    };
    if !names.is_empty() {
        y += 6.0;
        p.paragraph(
            Face::Ui,
            12.0,
            x,
            y,
            wid,
            &tf!(
                "Özel ad sayılanlar: {}",
                "Taken as names: {}",
                names.join(", ")
            ),
            pal.muted,
        );
        y += 24.0;
    }
    y - page.y + 12.0
}

// ---- Pinned -----------------------------------------------------------------------------------

fn draw_pinned(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, page: Rect) -> f32 {
    let pal = g.c.pal;
    let x = page.x + 12.0;
    let wid = page.w - 24.0;
    let mut y = page.y + 12.0;
    let pinned = s.prefs.pinned.clone();
    w::label(p, &g.c, x + 4.0, y, tl("Sabitlenen", "Pinned"));
    y += 24.0;
    if pinned.is_empty() {
        y += w::infobar(
            p,
            &g.c,
            x,
            y,
            wid,
            STAR,
            pal.accent,
            g.c.info_bg,
            g.c.info_line,
            &tf!(
                "Sözcükleri burada tutmak için yıldızla ya da {} ile sabitleyin.",
                "Pin a word with the star or {} to keep it here.",
                label("Ctrl+D")
            ),
        ) + 12.0;
    }
    for wd in &pinned {
        let r = Rect::new(x, y, wid, 34.0);
        g.row(p, r, Hit::Open(wd.clone()));
        p.icon(STAR, 13.0, r.x + 16.0, r.cy(), pal.accent);
        p.text(Face::Ui, 13.5, r.x + 32.0, r.cy(), wd, pal.text, r.w - 80.0);
        let gloss = match s.store.lookup(wd) {
            Lookup::Found(es) => es
                .first()
                .and_then(|e| e.meanings.first())
                .map(|m| m.text.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let nw = p.measure(Face::Ui, 13.5, wd);
        p.text(
            Face::Ui,
            12.0,
            r.x + 44.0 + nw,
            r.cy(),
            &gloss,
            pal.muted,
            r.w - 90.0 - nw,
        );
        let un = Rect::new(r.right() - 32.0, r.y + 3.0, 28.0, 28.0);
        g.icon_btn(p, un, glyph::CLOSE, Hit::Unpin(wd.clone()), false);
        y += 36.0;
    }
    y += 12.0;
    let hist = recent_items(&s.prefs.history, s.prefs.ozel, 20);
    if !hist.is_empty() {
        w::label(p, &g.c, x + 4.0, y, tl("Son bakılanlar", "Recent"));
        y += 24.0;
        let (labels, hits): (Vec<_>, Vec<_>) = hist.into_iter().unzip();
        let hovered = hits.iter().position(|hit| g.hovered(hit));
        let (rects, height) = w::chip_rows(p, g.anim, &g.c, x, y, wid, &labels, hovered, "recent");
        for (r, hit) in rects.into_iter().zip(hits) {
            g.hit(r, hit);
        }
        y += height + 12.0;
    }
    y - page.y
}

// ---- Reverse search ---------------------------------------------------------------------------

fn draw_reverse(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, page: Rect) -> f32 {
    use crate::app::ReverseState;
    let pal = g.c.pal;
    let x = page.x + 12.0;
    let wid = page.w - 24.0;
    let mut y = page.y + 12.0;

    // The description.
    let field = Rect::new(x, y, wid, 34.0);
    p.frame(field, RADIUS, pal.field, pal.line);
    let focus = s.focus == Some(Field::Reverse);
    let ft = w::hover_t(g.anim, "reverse-focus", focus);
    let grow = (field.w - 2.0) * ft;
    p.fill(
        Rect::new(
            field.x + 1.0 + (field.w - 2.0 - grow) / 2.0,
            field.bottom() - 2.0,
            grow,
            2.0,
        ),
        pal.accent,
    );
    let inner = Rect::new(field.x + 10.0, field.y + 4.0, field.w - 40.0, field.h - 8.0);
    s.reverse_area = g.screen_rect(inner);
    let colors = FieldColors {
        text: pal.text,
        placeholder: pal.muted,
        selection: pal.selection,
        caret: pal.text,
    };
    s.reverse_field.draw_blinking(
        p,
        g.anim,
        "reverse",
        s.blink,
        inner,
        Face::Ui,
        14.0,
        &colors,
        tl(
            "Aklınıza gelmeyen sözcüğü anlatın: açık yerde duyulan korku",
            "Describe the word you can't recall: fear of open places",
        ),
        focus,
    );
    let frame = Rect::new(field.x, field.y, field.w - 30.0, field.h);
    s.reverse_frame = g.screen_rect(frame);
    g.hit(frame, Hit::ReverseField);
    y += 46.0;

    // The word type.
    let mut labels = vec![tl("Tümü", "All")];
    labels.extend(crate::reverse::KINDS);
    let hov = match &g.hover {
        Some(Hit::ReverseKind(k)) => Some(k.map_or(0, |k| k + 1)),
        _ => None,
    };
    let seg = Rect::new(x, y, wid.min(460.0), 30.0);
    let segs = w::segmented_text(
        p,
        g.anim,
        &g.c,
        seg,
        &labels,
        s.reverse_kind.map_or(0, |k| k + 1),
        hov,
        "reverse-kind",
    );
    for (i, r) in segs.into_iter().enumerate() {
        g.hit(r, Hit::ReverseKind(i.checked_sub(1)));
    }
    y += 42.0;

    let note = match &s.reverse_state {
        ReverseState::NoDictionary if s.dict_busy => Some(
            tl(
                "Çevrim dışı sözlük indiriliyor. Bitince burada aranabilir.",
                "The offline dictionary is being downloaded. It can be searched here when it is done.",
            )
            .to_string(),
        ),
        ReverseState::NoDictionary => Some(
            tl(
                "Anlamdan bulma çevrim dışı sözlükten yapılır. Ayarlar'dan indirin.",
                "Finding by meaning works from the offline dictionary. Download it in Settings.",
            )
            .to_string(),
        ),
        ReverseState::Building => Some(
            tl(
                "Anlamların dizini hazırlanıyor (bir kez, sözlük her değiştiğinde yeniden)…",
                "Building the index of meanings (once, and again whenever the dictionary changes)…",
            )
            .to_string(),
        ),
        ReverseState::Failed(why, _) => Some(tf!(
            "Dizin hazırlanamadı: {}",
            "The index could not be built: {}",
            crate::lang::plain_error(why)
        )),
        ReverseState::Idle => s.meaning.failed.as_ref().map(|why| {
            tf!(
                "Anlam modeli çalışmadı, sözcüklerle aranıyor: {}",
                "The meaning model did not run, searching by words: {}",
                why
            )
        }),
    };
    if let Some(note) = note {
        y += w::infobar(
            p,
            &g.c,
            x,
            y,
            wid,
            glyph::INFO,
            pal.accent,
            g.c.info_bg,
            g.c.info_line,
            &note,
        ) + 12.0;
    }

    if s.reverse_state == ReverseState::NoDictionary {
        return y - page.y;
    }
    if s.reverse_field.text().trim().is_empty() {
        let n = s.reverse.as_ref().map_or(0, |e| e.meanings as u64);
        let how = if s.meaning.installed.is_some() && s.meaning.failed.is_none() {
            tf!(
                "{} anlam · anlam yakınlığına göre arar",
                "{} meanings · searches by closeness of meaning",
                fmt_n(n)
            )
        } else {
            tf!(
                "{} anlam · anlamlardaki sözcüklerle arar",
                "{} meanings · searches by the words of the meanings",
                fmt_n(n)
            )
        };
        p.text(Face::Ui, 12.5, x + 4.0, y + 10.0, &how, pal.muted, wid);
        y += 30.0;
        if crate::reverse::files::SUPPORTED && s.meaning.installed.is_none() {
            let text = tl(
                "Başka sözcüklerle anlattıklarınızı da bulması için bir anlam modeli indirin. Model bu bilgisayarda çalışır.",
                "Download a meaning model to also find what you describe in other words. It runs on this computer.",
            );
            p.paragraph(Face::Ui, 12.5, x + 4.0, y, wid - 8.0, text, pal.muted);
            y += p.paragraph_height(Face::Ui, 12.5, wid - 8.0, text) + 10.0;
            let label = tl("Modelleri göster", "Show the models");
            let bw = w::text_button_w(p, label);
            let r = Rect::new(x + 4.0, y, bw, 28.0);
            g.btn(p, r, label, Hit::ModelCard, false);
            y += 36.0;
        }
        return y - page.y;
    }
    if s.reverse_results.is_empty()
        && s.reverse.is_some()
        && s.reverse_state == ReverseState::Idle
        && !s.meaning.waiting()
    {
        p.text(
            Face::Ui,
            12.5,
            x + 4.0,
            y + 10.0,
            tl("Uyan bir anlam bulunamadı.", "No meaning fits."),
            pal.muted,
            wid,
        );
        return y + 24.0 - page.y;
    }
    for f in s.reverse_results.clone() {
        let r = Rect::new(x, y, wid, 46.0);
        g.row(p, r, Hit::Open(f.word.clone()));
        p.text(
            Face::Semibold,
            13.5,
            r.x + 12.0,
            r.y + 15.0,
            &f.word,
            pal.text,
            r.w - 24.0,
        );
        // The word type, then the words that only point to this one.
        let beside = match (f.kind.is_empty(), f.names.is_empty()) {
            (_, true) => f.kind.clone(),
            (true, false) => f.names.clone(),
            (false, false) => format!("{} · {}", f.kind, f.names),
        };
        if !beside.is_empty() {
            let nw = p.measure(Face::Semibold, 13.5, &f.word);
            let room = r.w - 34.0 - nw;
            if room > 40.0 {
                let beside = p.elide(Face::Ui, 11.5, &beside, room);
                let at = r.x + 22.0 + nw;
                p.text(Face::Ui, 11.5, at, r.y + 15.0, &beside, pal.muted, room);
            }
        }
        p.text(
            Face::Ui,
            12.0,
            r.x + 12.0,
            r.y + 33.0,
            &f.text,
            pal.muted,
            r.w - 24.0,
        );
        y += 48.0;
    }
    y + 12.0 - page.y
}

// ---- Database ---------------------------------------------------------------------------------

fn draw_database(
    s: &mut Sozluk,
    g: &mut Pg<'_>,
    p: &mut Painter,
    page: Rect,
    focused: bool,
) -> f32 {
    let pal = g.c.pal;
    let x = page.x + 12.0;
    let wid = (page.w - 24.0).min(640.0);
    let mut y = page.y + 12.0;

    // ---- Ayarlar: everything that can be set ----
    y += section(p, &g.c, x, y, tl("AYARLAR", "SETTINGS"));

    // Appearance. Without a backdrop its row and its note go, and the language row moves up.
    let (card_h, lang_up) = appearance_card(HAS_BACKDROP);
    let card = Rect::new(x, y, wid, card_h);
    w::card(p, &g.c, card);
    p.text(
        Face::Semibold,
        13.5,
        card.x + 14.0,
        card.y + 20.0,
        tl("Görünüm", "Appearance"),
        pal.text,
        wid,
    );
    let seg_w = (card.w - 130.0).min(300.0);
    p.text(
        Face::Ui,
        12.5,
        card.x + 14.0,
        card.y + 56.0,
        tl("Tema", "Theme"),
        pal.muted,
        100.0,
    );
    let r = Rect::new(card.right() - 14.0 - seg_w, card.y + 42.0, seg_w, 30.0);
    let hov = match &g.hover {
        Some(Hit::Theme(i)) => Some(*i),
        _ => None,
    };
    let segs = w::segmented_text(
        p,
        g.anim,
        &g.c,
        r,
        &[
            tl("Sistem", "System"),
            tl("Açık", "Light"),
            tl("Koyu", "Dark"),
        ],
        s.prefs.mode.index(),
        hov,
        "theme-card",
    );
    for (i, r) in segs.into_iter().enumerate() {
        g.hit(r, Hit::Theme(i));
    }
    if HAS_BACKDROP {
        draw_backdrop_row(s, g, p, card, seg_w);
    }
    p.text(
        Face::Ui,
        12.5,
        card.x + 14.0,
        card.y + 136.0 - lang_up,
        "Dil · Language",
        pal.muted,
        110.0,
    );
    let r = Rect::new(
        card.right() - 14.0 - seg_w,
        card.y + 122.0 - lang_up,
        seg_w,
        30.0,
    );
    let hov = match &g.hover {
        Some(Hit::Lang(i)) => Some(*i),
        _ => None,
    };
    let names: Vec<&str> = crate::lang::Lang::ALL.iter().map(|l| l.name()).collect();
    let segs = w::segmented_text(
        p,
        g.anim,
        &g.c,
        r,
        &names,
        s.prefs.lang.index(),
        hov,
        "lang",
    );
    for (i, r) in segs.into_iter().enumerate() {
        g.hit(r, Hit::Lang(i));
    }
    y += card.h + 12.0;

    y += draw_switches(s, g, p, x, y, wid) + 12.0;
    y += draw_saved_names(s, g, p, x, y, wid, focused) + 12.0;

    if let Some(until) = s.live_blocked_until
        && until > Instant::now()
    {
        let secs = (until - Instant::now()).as_secs();
        y += w::infobar(
            p,
            &g.c,
            x,
            y,
            wid,
            glyph::WARN,
            pal.warn,
            g.c.warn_card,
            g.c.warn_line,
            &tf!(
                "sozluk.gov.tr yavaşlamamızı istedi. Canlı aramalar {secs} sn daha bekleyecek; yerel olan her şey çalışıyor.",
                "sozluk.gov.tr asked us to slow down. Live lookups wait {secs} s more; everything local keeps working."
            ),
        ) + 10.0;
    }

    // ---- Dosyalar: what is downloaded, numbers only ----
    y += 8.0;
    y += section(p, &g.c, x, y, tl("DOSYALAR", "FILES"));
    y += draw_files_update(s, g, p, x, y, wid) + 12.0;

    // Güncel Türkçe Sözlük.
    let (ok, nf, err) = s.counts.unwrap_or((0, 0, 0));
    let (asked, whole) =
        crate::dict::crawl_progress((ok, nf, err), s.crawl_words, s.ix.builtin_len());
    let done = asked as f32 / whole.max(1) as f32;
    let installed = s
        .dict_installed
        .as_ref()
        .map(|snap| snap.written.clone())
        .filter(|w| !w.is_empty())
        .unwrap_or_else(|| "—".to_string());
    let mut rows: Vec<(String, String)> = Vec::new();
    if s.store.has_crawl() {
        rows.push((
            tl("İndirilen", "Downloaded").into(),
            tf!(
                "{} / {} (%{})",
                "{} of {} ({}%)",
                fmt_n(asked),
                fmt_n(whole),
                crate::lang::decimal(f64::from(done) * 100.0, 1)
            ),
        ));
        rows.push((tl("Bulunan", "Found").into(), fmt_n(ok)));
    }
    rows.push((
        tl("Çok sözcüklü", "Multiword").into(),
        fmt_n(s.ix.multiword as u64),
    ));
    if s.store.has_crawl() {
        rows.push((
            tl("Bu biçimde bulunmayan", "Not found under that form").into(),
            fmt_n(nf),
        ));
        rows.push((tl("Yeniden denenecek", "To retry").into(), fmt_n(err)));
    }
    rows.push((
        tl("Saklanan canlı yanıtlar", "Live answers kept").into(),
        fmt_n(s.cache_n),
    ));
    rows.push((
        tl("Madde listesi", "Headword list").into(),
        match s.ix.added_len() {
            0 => s.ix.fetched.clone(),
            k => tf!(
                "{} · sözlükten {} yeni",
                "{} · {} new from the dictionary",
                s.ix.fetched,
                fmt_n(k as u64)
            ),
        },
    ));
    rows.push((tl("Kurulu", "Installed").into(), installed));
    let bar = s.store.has_crawl().then_some(done);
    let empty = (!s.store.has_crawl()).then(no_db_text);
    y += stat_card(
        g,
        p,
        Rect::new(x, y, wid, 0.0),
        tl("Güncel Türkçe Sözlük", "Current Turkish Dictionary"),
        bar,
        empty,
        &rows,
    ) + 12.0;

    // TDK's other dictionaries: numbers, the dictionaries to show and the file's delete.
    y += other::settings(s, g, p, Rect::new(x, y, wid, 0.0)) + 12.0;

    if std::mem::take(&mut s.show_model) {
        s.scroll[Tab::Database.index()] = (y - page.y - 12.0).max(0.0);
        g.anim.wake_at(Instant::now());
    }
    y += draw_model(s, g, p, x, y, wid) + 12.0;

    // The history notes.
    let rows: Vec<(String, String)> = match s.history.as_ref() {
        Some(h) => vec![
            (
                tl("Geçmişi olan söz", "Words with a history").into(),
                fmt_n(h.words),
            ),
            (
                tl("Yazımı değişen söz", "Words respelled").into(),
                fmt_n(h.spellings),
            ),
            (tl("Kaynaklar", "Sources").into(), h.sources_text()),
            (
                tl("Dosya", "File").into(),
                format!("history.sqlite · {}", file_size(h.size)),
            ),
            (
                tl("Son güncelleme", "Last updated").into(),
                if h.built.is_empty() {
                    "—".into()
                } else {
                    h.built.clone()
                },
            ),
        ],
        None => Vec::new(),
    };
    let status = crate::history::status_text(s.history.as_ref(), s.prefs.auto_dict);
    let empty = s.history.is_none().then_some(status.as_str());
    y += stat_card(
        g,
        p,
        Rect::new(x, y, wid, 0.0),
        tl("Geçmiş notları", "History notes"),
        None,
        empty,
        &rows,
    ) + 12.0;

    let b1 = w::text_button_w(p, tl("Yeniden oku", "Read again"));
    g.btn(
        p,
        Rect::new(x, y, b1, 28.0),
        tl("Yeniden oku", "Read again"),
        Hit::DbRefresh,
        false,
    );
    let b2 = w::text_button_w(p, tl("Klasörü göster", "Show folder"));
    g.btn(
        p,
        Rect::new(x + 8.0 + b1, y, b2, 28.0),
        tl("Klasörü göster", "Show folder"),
        Hit::DbFolder,
        false,
    );
    y += 40.0;

    if let Some(path) = s.store.crawl_file() {
        let dir = path
            .parent()
            .map_or_else(|| path.clone(), |d| d.to_path_buf());
        p.paragraph(
            Face::Ui,
            11.5,
            x + 2.0,
            y,
            wid,
            &dir.display().to_string(),
            pal.muted,
        );
        y += 20.0;
    }
    let _ = Mode::ALL;
    y + 12.0 - page.y
}

/// A section's small capitals title over its cards. Returns the height taken.
fn section(p: &mut Painter, c: &Colors, x: f32, y: f32, text: &str) -> f32 {
    p.text(
        Face::Semibold,
        11.5,
        x + 4.0,
        y + 8.0,
        text,
        c.pal.muted,
        300.0,
    );
    22.0
}

/// A size in bytes as Settings shows it: KiB under a megabyte, else MB with one decimal.
pub(super) fn file_size(n: u64) -> String {
    if n < 1 << 20 {
        format!("{} KiB", fmt_n(n.div_ceil(1024)))
    } else {
        format!("{} MB", crate::lang::decimal(n as f64 / 1_048_576.0, 1))
    }
}

/// A card of numbers: a title, an optional progress bar, then a key on the left and its value
/// on the right per row (or `empty`, a paragraph, when there is nothing to count). `card.h` is
/// ignored. Returns the height.
fn stat_card(
    g: &mut Pg<'_>,
    p: &mut Painter,
    card: Rect,
    title: &str,
    bar: Option<f32>,
    empty: Option<&str>,
    rows: &[(String, String)],
) -> f32 {
    let pal = g.c.pal;
    let inner = card.w - 28.0;
    let top = if bar.is_some() { 52.0 } else { 40.0 };
    let empty_h = empty.map_or(0.0, |t| p.paragraph_height(Face::Ui, 12.5, inner, t) + 10.0);
    let h = top + empty_h + 22.0 * rows.len() as f32;
    let card = Rect::new(card.x, card.y, card.w, h);
    w::card(p, &g.c, card);
    p.text(
        Face::Semibold,
        13.5,
        card.x + 14.0,
        card.y + 20.0,
        title,
        pal.text,
        inner,
    );
    if let Some(done) = bar {
        let r = Rect::new(card.x + 14.0, card.y + 38.0, inner, 4.0);
        p.rbox(r, 2.0, pal.hover);
        let shown: f32 = g.anim.value(("stat-bar", title), done, fluent::MOVE_LARGE);
        p.rbox(
            Rect::new(r.x, r.y, r.w * shown.clamp(0.0, 1.0), 4.0),
            2.0,
            pal.accent,
        );
    }
    if let Some(text) = empty {
        p.paragraph(
            Face::Ui,
            12.5,
            card.x + 14.0,
            card.y + top - 4.0,
            inner,
            text,
            pal.muted,
        );
    }
    let mut ry = card.y + top + empty_h + 8.0;
    for (k, v) in rows {
        // The value gets what the key leaves, the key at least a third.
        let kw = p.measure(Face::Ui, 12.5, k).min(inner / 3.0);
        let v = p.elide(Face::Ui, 12.5, v, inner - kw - 16.0);
        let vw = p.measure(Face::Ui, 12.5, &v);
        p.text(
            Face::Ui,
            12.5,
            card.x + 14.0,
            ry,
            k,
            pal.muted,
            inner - vw - 16.0,
        );
        p.text_right(Face::Ui, 12.5, card.right() - 14.0, ry, &v, pal.text);
        ry += 22.0;
    }
    h
}

/// A switch row: the label on the left, the switch on the right, the whole row a hit. A row
/// that is not `live` is greyed and cannot be pressed.
#[allow(clippy::too_many_arguments)]
fn switch_row(
    g: &mut Pg<'_>,
    p: &mut Painter,
    card: Rect,
    y: f32,
    label: &str,
    (on, live): (bool, bool),
    hit: Hit,
    id: &'static str,
) {
    let pal = g.c.pal;
    let tr = Rect::new(card.right() - 52.0, y + 12.0, 38.0, 20.0);
    w::toggle(p, g.anim, &g.c, tr, on, id);
    p.text(
        Face::Ui,
        13.0,
        card.x + 14.0,
        tr.cy(),
        label,
        if live { pal.text } else { pal.faint },
        card.w - 80.0,
    );
    if live {
        g.hit(Rect::new(card.x, y, card.w, 44.0), hit);
        g.ring_at(tr, tr.h / 2.0);
    }
}

/// What the updater adds under the switches: its state (`state_h`, the paragraph's height),
/// then perhaps its switch, then perhaps a row of buttons.
#[derive(Clone, Copy)]
struct UpdateRows {
    state_h: f32,
    switch: bool,
    buttons: bool,
}

/// The switches card's height: three heads of 30, `rows` switch rows of 44, the no-tray note
/// (22), the updater's rows, and the same 8 px under whatever comes last.
fn switches_height(rows: usize, no_tray: bool, update: Option<UpdateRows>) -> f32 {
    const PAD: f32 = 8.0;
    let mut h = 6.0 + 3.0 * 30.0 + rows as f32 * 44.0;
    if no_tray {
        h += 22.0;
    }
    if let Some(u) = update {
        h += u.state_h;
        // 6 px between the state and a row under it.
        if u.switch {
            h += 6.0 + 44.0;
        }
        if u.buttons {
            h += if u.switch { 0.0 } else { 6.0 } + 26.0;
        }
    }
    h + PAD
}

/// The card of switches in three groups: the tray, search, and updates (with the app's own
/// update state and buttons where it can be updated). Returns the height.
fn draw_switches(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, x: f32, y: f32, wid: f32) -> f32 {
    let pal = g.c.pal;
    let text_w = wid - 28.0;
    let no_tray = s.tray_unavailable;
    let update = s.updater.as_ref().map(|u| {
        let (state, warn) = u.status();
        (
            state,
            warn,
            u.files().is_some(),
            u.can_install(),
            u.can_check(),
            u.download_page(),
        )
    });
    // The start-at-sign-in switch's line, when the system has something the switch cannot show.
    let autostart_note = s.autostart.note();
    let autostart_note_h = autostart_note.as_ref().map_or(0.0, |(n, _)| {
        // A path in it is broken anywhere rather than run past the card.
        p.paragraph_height_wrapped(Face::Ui, 12.0, text_w, n, Wrap::Anywhere) + 8.0
    });
    let state_h = update.as_ref().map_or(0.0, |(state, ..)| {
        p.paragraph_height(Face::Ui, 12.5, text_w, state)
    });
    // Seven rows with the start-at-sign-in switch, and its line under it.
    let h = autostart_note_h
        + switches_height(
            7 + usize::from(crate::hotkey::SUPPORTED),
            no_tray,
            update
                .as_ref()
                .map(|(_, _, usable, install, check, page)| UpdateRows {
                    state_h,
                    switch: *usable,
                    buttons: if *usable { *install || *check } else { *page },
                }),
        );
    let card = Rect::new(x, y, wid, h);
    w::card(p, &g.c, card);
    let mut ry = card.y + 6.0;
    let head = |p: &mut Painter, ry: &mut f32, text: &str| {
        p.text(
            Face::Semibold,
            13.5,
            card.x + 14.0,
            *ry + 18.0,
            text,
            pal.text,
            text_w,
        );
        *ry += 30.0;
    };

    head(p, &mut ry, tl("Tepsi", "Tray"));
    for (label, on, hit, id) in [
        (
            tl("Kapatınca tepsiye gönder", "Close to tray"),
            s.prefs.tray_close,
            Hit::TrayClose,
            "tray-close",
        ),
        (
            tl("Küçültünce tepsiye gönder", "Minimise to tray"),
            s.prefs.tray_min,
            Hit::TrayMin,
            "tray-min",
        ),
    ] {
        // Without a tray, a switch that is on can still be turned off.
        switch_row(g, p, card, ry, label, (on, !no_tray || on), hit, id);
        ry += 44.0;
    }
    if no_tray {
        p.text(
            Face::Ui,
            12.0,
            card.x + 14.0,
            ry + 6.0,
            if s.tray_retry.is_some() {
                tl(
                    "Tepsi henüz hazır değil; yeniden deneniyor.",
                    "The tray is not ready yet; trying again.",
                )
            } else {
                tl(
                    "Bu sistemde tepsi simgesi yok.",
                    "No tray icon on this system.",
                )
            },
            pal.muted,
            text_w,
        );
        ry += 22.0;
    }
    // Shown as the system has it (`autostart::state`), not as a saved setting; it works without
    // a tray too (the window then opens as usual).
    switch_row(
        g,
        p,
        card,
        ry,
        tl("Oturum açılınca başlat", "Start at sign-in"),
        (s.autostart.on(), true),
        Hit::Autostart,
        "autostart",
    );
    ry += 44.0;
    if let Some((note, warn)) = &autostart_note {
        p.paragraph_wrapped(
            Face::Ui,
            12.0,
            card.x + 14.0,
            ry - 4.0,
            text_w,
            note,
            // A turn that did not take is a warning, as the updater's state is.
            if *warn { pal.warn } else { pal.muted },
            Wrap::Anywhere,
        );
        ry += autostart_note_h;
    }

    head(p, &mut ry, tl("Arama", "Search"));
    for (label, on, hit, id) in [
        (
            tl(
                "Eksik madde için sozluk.gov.tr'ye sor",
                "Ask sozluk.gov.tr when an entry is missing",
            ),
            s.prefs.live,
            Hit::DbLive,
            "live",
        ),
        (
            tl("Geçmiş notlarını göster", "Show history notes"),
            s.prefs.history_notes,
            Hit::DbHistory,
            "history-notes",
        ),
        (
            tl(
                "TDK'nin öbür sözlüklerini maddelerin altında göster",
                "Show TDK's other dictionaries below entries",
            ),
            s.prefs.ozel,
            Hit::OzelToggle,
            "ozel",
        ),
    ] {
        switch_row(g, p, card, ry, label, (on, true), hit, id);
        ry += 44.0;
    }
    if crate::hotkey::SUPPORTED {
        switch_row(
            g,
            p,
            card,
            ry,
            tl(
                "Seçili sözcüğü her yerden Ctrl+Alt+K ile ara",
                "Look up the selected word anywhere with Ctrl+Alt+K",
            ),
            (s.prefs.lookup_key, true),
            Hit::LookupKey,
            "lookup-key",
        );
        ry += 44.0;
    }

    head(p, &mut ry, tl("Güncellemeler", "Updates"));
    switch_row(
        g,
        p,
        card,
        ry,
        tl(
            "Sözlüğü günde bir kez denetle, yenisi varsa indir",
            "Check the dictionary daily, download a newer one",
        ),
        (s.prefs.auto_dict, true),
        Hit::DictAuto,
        "auto-dict",
    );
    ry += 44.0;
    if let Some((state, warn, usable, install, check, page)) = update {
        p.paragraph(
            Face::Ui,
            12.5,
            card.x + 14.0,
            ry,
            text_w,
            &state,
            if warn { pal.warn } else { pal.muted },
        );
        ry += state_h + 6.0;
        if usable {
            switch_row(
                g,
                p,
                card,
                ry,
                tl(
                    "Yeni sürümü günde bir kez denetle",
                    "Look for a new version once a day",
                ),
                (s.prefs.update_check, true),
                Hit::UpdateAuto,
                "update-auto",
            );
            ry += 44.0;
            let mut bx = card.x + 14.0;
            for (shown, label, hit, primary) in [
                (install, tl("Güncelle", "Update"), Hit::UpdateGo, true),
                (
                    check,
                    tl("Uygulamayı güncelle", "Update the app"),
                    Hit::UpdateCheck,
                    false,
                ),
            ] {
                if shown {
                    let bw = w::text_button_w(p, label);
                    g.btn(p, Rect::new(bx, ry, bw, 26.0), label, hit, primary);
                    bx += bw + 8.0;
                }
            }
        } else if page {
            let label = tl("İndirme sayfası", "Download page");
            let bw = w::text_button_w(p, label);
            g.btn(
                p,
                Rect::new(card.x + 14.0, ry, bw, 26.0),
                label,
                Hit::UpdatePage,
                false,
            );
        }
    }
    h
}

/// The row at the top of Dosyalar: how the dictionary files stand, and one button that checks
/// and downloads all of them (the dictionary, the other dictionaries and the history file).
/// Returns the height.
fn draw_files_update(
    s: &mut Sozluk,
    g: &mut Pg<'_>,
    p: &mut Painter,
    x: f32,
    y: f32,
    wid: f32,
) -> f32 {
    let pal = g.c.pal;
    let mb = |n: u64| crate::lang::decimal(n as f64 / 1_048_576.0, 1);
    let (state, warn, part) = match &s.dict {
        Some(Event::Checking) => (tl("Denetleniyor…", "Checking…").to_string(), false, None),
        Some(Event::Progress(n, Some(t))) => (
            tf!(
                "İndiriliyor: {} / {} MB",
                "Downloading: {} of {} MB",
                mb(*n),
                mb(*t)
            ),
            false,
            Some(*n as f32 / (*t).max(1) as f32),
        ),
        Some(Event::Progress(n, None)) => (
            tf!("İndiriliyor: {} MB", "Downloading: {} MB", mb(*n)),
            false,
            None,
        ),
        Some(Event::UpToDate(_)) => (
            tl(
                "Tüm sözlük dosyaları güncel",
                "All dictionary files are up to date",
            )
            .into(),
            false,
            None,
        ),
        Some(Event::Ready(snap)) if snap.written.is_empty() => {
            (tl("Güncellendi", "Updated").to_string(), false, None)
        }
        Some(Event::Ready(snap)) => (
            tf!("Güncellendi ({})", "Updated ({})", snap.written),
            false,
            None,
        ),
        Some(Event::Failed(why)) => (
            tf!("Olmadı: {}", "Failed: {}", crate::lang::plain_error(why)),
            true,
            None,
        ),
        None if s.dict_installed.is_some() => (
            tl("Sözlük dosyaları kurulu", "Dictionary files installed").into(),
            false,
            None,
        ),
        None => (
            tl("Henüz indirilmedi", "Not downloaded yet").to_string(),
            false,
            None,
        ),
    };
    let checked = (s.prefs.dict_checked > 0).then(|| {
        let ago = crate::app::unix_now().saturating_sub(s.prefs.dict_checked);
        tf!("Son denetim: {}", "Last checked: {}", ago_text(ago))
    });
    let label = tl("Şimdi güncelle", "Update now");
    let bw = w::text_button_w(p, label).max(110.0);
    let card = Rect::new(x, y, wid, if part.is_some() { 72.0 } else { 62.0 });
    w::card(p, &g.c, card);
    let text_w = card.w - 28.0 - bw - 12.0;
    let line1 = if checked.is_some() {
        card.y + 22.0
    } else {
        card.y + 31.0
    };
    p.text(
        Face::Ui,
        13.0,
        card.x + 14.0,
        line1,
        &state,
        if warn { pal.warn } else { pal.text },
        text_w,
    );
    if let Some(checked) = &checked {
        p.text(
            Face::Ui,
            12.0,
            card.x + 14.0,
            card.y + 42.0,
            checked,
            pal.muted,
            text_w,
        );
    }
    if let Some(t) = part {
        let bar = Rect::new(card.x + 14.0, card.y + 60.0, card.w - 28.0, 4.0);
        p.rbox(bar, 2.0, pal.hover);
        p.rbox(
            Rect::new(bar.x, bar.y, bar.w * t.clamp(0.0, 1.0), 4.0),
            2.0,
            pal.accent,
        );
    }
    let r = Rect::new(card.right() - 14.0 - bw, card.y + 14.0, bw, 34.0);
    if s.dict_busy {
        p.frame(r, 5.0, pal.field, pal.line);
        p.text_center(Face::Ui, 13.0, r, label, pal.faint);
    } else {
        g.btn(p, r, label, Hit::DictCheck, true);
    }
    card.h
}

/// The meaning model's card ("Anlamdan" tab): what it is for, then each size with its button, and
/// the running download. Returns the height.
fn draw_model(s: &Sozluk, g: &mut Pg<'_>, p: &mut Painter, x: f32, y: f32, wid: f32) -> f32 {
    use crate::reverse::files::{Event as E, SIZES, SUPPORTED};
    let pal = g.c.pal;
    let m = &s.meaning;
    let inner = wid - 28.0;
    let about = if SUPPORTED {
        tl(
            "İndirilirse Anlamdan sekmesi başka sözcüklerle anlattıklarınızı da bulur. Model bu bilgisayarda çalışır; yazdıklarınız bir yere gönderilmez.",
            "With one, the By meaning tab also finds what you describe in other words. The model runs on this computer; what you type is not sent anywhere.",
        )
    } else {
        tl(
            "Intel işlemcili Mac'lerde anlam modeli çalışmaz; Anlamdan sekmesi sözcüklerle arar.",
            "The meaning model does not run on Intel Macs; the By meaning tab searches by words.",
        )
    };
    let about_h = p.paragraph_height(Face::Ui, 12.5, inner, about);
    let status = match (&m.failed, &m.download) {
        _ if m.stopping() => Some((tl("Durduruluyor…", "Stopping…").to_string(), false)),
        (_, Some((_, E::Progress(n, total)))) if *total > 0 => Some((
            tf!(
                "İndiriliyor: {} / {}",
                "Downloading: {} of {}",
                file_size(*n),
                file_size(*total)
            ),
            false,
        )),
        (_, Some((_, E::Progress(..)))) => {
            Some((tl("Denetleniyor…", "Checking…").to_string(), false))
        }
        (_, Some((_, E::Failed(why)))) => Some((
            tf!("Olmadı: {}", "Failed: {}", crate::lang::plain_error(why)),
            true,
        )),
        (Some(why), _) => Some((
            tf!("Model çalışmadı: {}", "The model did not run: {}", why),
            true,
        )),
        _ => None,
    };
    let status_h = status.as_ref().map_or(0.0, |(t, _)| {
        p.paragraph_height(Face::Ui, 12.5, inner, t) + if m.busy() { 18.0 } else { 8.0 }
    });
    const ROW: f32 = 48.0;
    let rows = if SUPPORTED { SIZES.len() } else { 0 };
    let h = 40.0 + about_h + 10.0 + rows as f32 * ROW + status_h + 4.0;
    let card = Rect::new(x, y, wid, h);
    w::card(p, &g.c, card);
    let left = card.x + 14.0;
    p.text(
        Face::Semibold,
        13.5,
        left,
        card.y + 20.0,
        tl("Anlam modeli", "Meaning model"),
        pal.text,
        inner,
    );
    let mut ry = card.y + 36.0;
    p.paragraph(Face::Ui, 12.5, left, ry, inner, about, pal.muted);
    ry += about_h + 10.0;
    for (i, size) in SIZES.iter().enumerate().take(rows) {
        let here = m.installed.as_ref().is_some_and(|k| k.size == i);
        let (label, hit) = match &m.download {
            Some((k, _)) if m.busy() && *k == i => (tl("Durdur", "Stop"), Hit::ModelCancel),
            _ if here => (tl("Sil", "Delete"), Hit::ModelRemove),
            _ => (tl("İndir", "Download"), Hit::ModelGet(i)),
        };
        let bw = w::text_button_w(p, label).max(76.0);
        let text_w = inner - bw - 12.0;
        let name = match size.key {
            "small" => tl("Küçük", "Small"),
            _ => tl("Orta: daha isabetli", "Medium: more accurate"),
        };
        p.text(Face::Ui, 13.0, left, ry + 12.0, name, pal.text, text_w);
        let sizes = if here {
            tf!("Kurulu · {}", "Installed · {}", file_size(size.disk()))
        } else {
            tf!(
                "{} indirilir, diskte {}",
                "{} to download, {} on the disk",
                file_size(size.download()),
                file_size(size.disk())
            )
        };
        p.text(Face::Ui, 12.0, left, ry + 31.0, &sizes, pal.muted, text_w);
        let r = Rect::new(card.right() - 14.0 - bw, ry + 7.0, bw, 28.0);
        // While one is downloaded only its Stop can be pressed.
        if m.stopping() || m.busy() && hit != Hit::ModelCancel {
            p.frame(r, RADIUS, pal.field, pal.line);
            p.text_center(Face::Ui, 12.5, r, label, pal.faint);
        } else {
            g.btn(p, r, label, hit, false);
        }
        ry += ROW;
    }
    if let Some((text, warn)) = status {
        let ink = if warn { pal.warn } else { pal.muted };
        p.paragraph(Face::Ui, 12.5, left, ry, inner, &text, ink);
        if let Some((_, E::Progress(n, total))) = &m.download
            && m.busy()
        {
            let bar = Rect::new(left, ry + status_h - 12.0, inner, 4.0);
            p.rbox(bar, 2.0, pal.hover);
            let done = (*n as f32 / (*total).max(1) as f32).clamp(0.0, 1.0);
            p.rbox(Rect::new(bar.x, bar.y, bar.w * done, 4.0), 2.0, pal.accent);
        }
    }
    h
}

/// How long ago, in words: "az önce", "12 dk önce", "3 saat önce", "2 gün önce".
fn ago_text(secs: u64) -> String {
    match secs {
        0..60 => tl("az önce", "just now").into(),
        60..3600 => tf!("{} dk önce", "{} min ago", secs / 60),
        3600..86_400 => tf!("{} saat önce", "{} h ago", secs / 3600),
        _ => tf!("{} gün önce", "{} days ago", secs / 86_400),
    }
}

/// The height of the appearance card and how far up its language row moves, with the backdrop
/// row and its note (`backdrop`) or without them.
fn appearance_card(backdrop: bool) -> (f32, f32) {
    if backdrop {
        (190.0, 0.0)
    } else {
        // Theme and language only, 40 px apart, with the same 12 px under the last row.
        (124.0, 40.0)
    }
}

/// The backdrop's row of the appearance card, and the note under the card's last row.
fn draw_backdrop_row(s: &mut Sozluk, g: &mut Pg<'_>, p: &mut Painter, card: Rect, seg_w: f32) {
    let pal = g.c.pal;
    p.text(
        Face::Ui,
        12.5,
        card.x + 14.0,
        card.y + 96.0,
        tl("Arka plan", "Backdrop"),
        pal.muted,
        100.0,
    );
    let r = Rect::new(card.right() - 14.0 - seg_w, card.y + 82.0, seg_w, 30.0);
    let hov = match &g.hover {
        Some(Hit::Backdrop(i)) => Some(*i),
        _ => None,
    };
    let segs = w::segmented_text(
        p,
        g.anim,
        &g.c,
        r,
        &[tl("Kapalı", "Off"), "Mica", tl("Akrilik", "Acrylic")],
        s.prefs.backdrop.index(),
        hov,
        "backdrop",
    );
    for (i, r) in segs.into_iter().enumerate() {
        g.hit(r, Hit::Backdrop(i));
    }
    p.text(
        Face::Ui,
        11.5,
        card.x + 14.0,
        card.y + 172.0,
        tl(
            "Windows 11: çubukların ve yan bölmelerin arkasında, pencere etkinken.",
            "Windows 11: behind the bars and side panes, while the window is active.",
        ),
        pal.muted,
        card.w - 28.0,
    );
}

fn draw_saved_names(
    s: &mut Sozluk,
    g: &mut Pg<'_>,
    p: &mut Painter,
    x: f32,
    y: f32,
    width: f32,
    focused: bool,
) -> f32 {
    let pal = g.c.pal;
    let card = Rect::new(
        x,
        y,
        width,
        92.0 + 38.0 * s.prefs.ignore.len().max(1) as f32,
    );
    w::card(p, &g.c, card);
    let x = x + 14.0;
    let width = width - 28.0;
    p.text(
        Face::Semibold,
        13.5,
        x,
        y + 20.0,
        tl("Özel adlar", "Proper names"),
        pal.text,
        width,
    );
    p.text(
        Face::Ui,
        12.0,
        x,
        y + 40.0,
        tl(
            "Denetle bu sözcükleri özel ad olarak kabul eder.",
            "Check treats these words as proper names.",
        ),
        pal.muted,
        width,
    );
    let add = Rect::new(x, y + 52.0, width, 32.0);
    let editing = s.name_editing.as_deref();
    let name_focus = focused && s.focus == Some(Field::Name);
    if editing.is_none() {
        (s.name_area, s.name_frame) =
            draw_name_editor(&mut s.name_field, s.blink, g, p, add, false, name_focus);
    }
    if s.prefs.ignore.is_empty() {
        p.text(
            Face::Ui,
            12.0,
            x,
            y + 108.0,
            tl("Kayıtlı özel ad yok.", "No saved names."),
            pal.muted,
            width,
        );
    }
    for (i, name) in s.prefs.ignore.iter().enumerate() {
        let row = Rect::new(x, y + 90.0 + 38.0 * i as f32, width, 32.0);
        if Some(name.as_str()) == editing {
            (s.name_area, s.name_frame) =
                draw_name_editor(&mut s.name_field, s.blink, g, p, row, true, name_focus);
            continue;
        }
        let delete = tl("Sil", "Delete");
        let edit = tl("Düzenle", "Edit");
        let dw = w::text_button_w(p, delete);
        let ew = w::text_button_w(p, edit);
        let dr = Rect::new(row.right() - dw, row.y, dw, row.h);
        let er = Rect::new(dr.x - ew - 6.0, row.y, ew, row.h);
        p.text(Face::Ui, 13.0, x, row.cy(), name, pal.text, er.x - x - 8.0);
        g.btn(p, er, edit, Hit::EditName(name.clone()), false);
        g.btn(p, dr, delete, Hit::DeleteName(name.clone()), false);
    }
    card.h
}

fn draw_name_editor(
    field: &mut TextField,
    blink: Option<Duration>,
    g: &mut Pg<'_>,
    p: &mut Painter,
    row: Rect,
    editing: bool,
    focused: bool,
) -> (Rect, Rect) {
    let pal = g.c.pal;
    let cancel = tl("Vazgeç", "Cancel");
    let save = if editing {
        tl("Kaydet", "Save")
    } else {
        tl("Ekle", "Add")
    };
    let cw = if editing {
        w::text_button_w(p, cancel) + 6.0
    } else {
        0.0
    };
    let sw = w::text_button_w(p, save);
    let right = row.right() - cw - sw;
    let outer = Rect::new(row.x, row.y, right - row.x - 6.0, row.h);
    // The field first, then its buttons: the keyboard's order on the Settings page.
    g.hit(outer, Hit::NameField);
    g.btn(
        p,
        Rect::new(right, row.y, sw, row.h),
        save,
        Hit::SaveName,
        true,
    );
    if editing {
        g.btn(
            p,
            Rect::new(row.right() - cw + 6.0, row.y, cw - 6.0, row.h),
            cancel,
            Hit::CancelName,
            false,
        );
    }
    p.frame(
        outer,
        RADIUS,
        pal.field,
        if focused { pal.accent } else { pal.line },
    );
    let inner = Rect::new(outer.x + 8.0, outer.y + 4.0, outer.w - 16.0, outer.h - 8.0);
    field.draw_blinking(
        p,
        g.anim,
        "proper-name",
        blink,
        inner,
        Face::Ui,
        14.0,
        &FieldColors {
            text: pal.text,
            placeholder: pal.muted,
            selection: pal.selection,
            caret: pal.text,
        },
        tl("Bir özel ad yazın", "Type a proper name"),
        focused,
    );
    (g.screen_rect(inner), g.screen_rect(outer))
}

/// The note beside a spelling fix, in the interface language.
fn why_text(why: &str) -> &'static str {
    match why {
        "written apart" => tl("ayrı yazılır", "written apart"),
        "TDK spelling of the stem" => tl("kökün TDK yazımı", "TDK spelling of the stem"),
        "colloquial" => tl("konuşma dili", "colloquial"),
        _ => tl("TDK yazımı", "TDK spelling"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_recent_chips_open_words_not_storage_keys() {
        use crate::ozel::{Dict, Scope};
        let history =
            ["kalem\tads", "kalem", "elma\tetms", "elma\tads", "deniz"].map(str::to_string);
        assert_eq!(
            recent_items(&history, false, 3),
            ["kalem", "elma", "deniz"].map(|word| (word.into(), Hit::Open(word.into())))
        );
        let ads = Scope::One(Dict::Ads);
        let etms = Scope::One(Dict::Etms);
        assert_eq!(
            recent_items(&history, true, 3),
            [("kalem", ads), ("kalem", Scope::All), ("elma", etms)]
                .map(|(word, scope)| (scope.label_word(word), Hit::Recent(word.into(), scope)))
        );
    }

    #[test]
    fn the_title_row_leaves_the_system_frame_its_buttons() {
        // Our own frame (Windows, Linux): the logo, the name after it, our window buttons.
        for full_screen in [false, true] {
            let own = title_row(false, full_screen);
            assert!(own.logo && own.caption_buttons);
            assert_eq!(own.name_x, 38.0);
        }
        // The system's frame (macOS): neither, and the name starts after its three buttons.
        let mac = title_row(true, false);
        assert!(!mac.logo && !mac.caption_buttons);
        assert_eq!(mac.name_x, chrome::TABS_LEFT);
        // In full screen the system hides them, and the name moves back to the margin.
        let full = title_row(true, true);
        assert!(!full.logo && !full.caption_buttons);
        assert_eq!(full.name_x, 13.0);
    }

    #[test]
    fn the_switches_card_ends_8_px_under_whatever_comes_last() {
        // The heads and six rows, ending with the dictionary's switch.
        let rows = 6.0 + 3.0 * 30.0 + 6.0 * 44.0;
        assert_eq!(switches_height(6, false, None), rows + 8.0);
        assert_eq!(switches_height(6, true, None), rows + 22.0 + 8.0);
        let state = |switch, buttons| {
            Some(UpdateRows {
                state_h: 17.0,
                switch,
                buttons,
            })
        };
        // The updater's state alone: 8 under its text, not 6 + 8.
        assert_eq!(
            switches_height(6, false, state(false, false)),
            rows + 17.0 + 8.0
        );
        // The download page's button: 6 under the text, then 8 under the button.
        assert_eq!(
            switches_height(6, false, state(false, true)),
            rows + 17.0 + 6.0 + 26.0 + 8.0
        );
        // Its switch, then its buttons right under the switch's row.
        assert_eq!(
            switches_height(6, false, state(true, true)),
            rows + 17.0 + 6.0 + 44.0 + 26.0 + 8.0
        );
        assert_eq!(
            switches_height(6, false, state(true, false)),
            rows + 17.0 + 6.0 + 44.0 + 8.0
        );
    }

    #[test]
    fn the_appearance_card_closes_up_without_a_backdrop() {
        assert_eq!(appearance_card(true), (190.0, 0.0));
        // The language row takes the backdrop row's place, and the card ends 12 px under it.
        let (h, up) = appearance_card(false);
        assert_eq!(122.0 - up, 82.0);
        assert_eq!(h, 122.0 - up + 30.0 + 12.0);
    }

    #[test]
    fn the_menu_bar_glyph_is_a_black_book_with_room_around_it() {
        let mut gfx = Gfx::new();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tray-glyph");
        std::fs::create_dir_all(&dir).unwrap();
        for side in [18, 36] {
            let glyph = tray_glyph(&mut gfx, side).unwrap();
            let png = mdshared_text::image::encode_png(&glyph);
            std::fs::write(dir.join(format!("{side}.png")), png).unwrap();
            let alpha = |x: u32, y: u32| glyph.rgba[((y * side + x) * 4 + 3) as usize];
            let (pixels, _) = glyph.rgba.as_chunks::<4>();
            assert!(pixels.iter().all(|p| p[..3] == [0, 0, 0]));
            assert!(pixels.iter().any(|p| p[3] > 200));
            // Nothing on the outermost pixels, and the two pages mirror each other.
            for i in 0..side {
                for (x, y) in [(i, 0), (i, side - 1), (0, i), (side - 1, i)] {
                    assert_eq!(alpha(x, y), 0, "{side}: {x} {y}");
                }
            }
            for y in 0..side {
                for x in 0..side / 2 {
                    assert!(alpha(x, y).abs_diff(alpha(side - 1 - x, y)) <= 8);
                }
            }
        }
    }

    #[test]
    fn a_meaning_that_points_to_a_headword_with_a_comma_opens_it_whole() {
        // Fix 3: the targets `/gts-yeni` names are kept as they are.
        let es = crate::dict::parse(
            r#"[{"madde":"x","ozelMi":false,"anlamlarListe":[{"anlam":null,"sozcukTuru":"isim",
                "anlamReferans":[{"hedef_madde":"a, A"},{"hedef_madde":"yazar"}]}]}]"#,
        )
        .unwrap();
        let m = &es[0].meanings[0];
        assert_eq!(m.text, "► a, A, yazar");
        assert_eq!(
            redirect_targets(m, m.text.strip_prefix('►').unwrap()),
            ["a, A", "yazar"]
        );
        // The old shape: one target as its text says, a ` (` note cut off.
        let old = crate::dict::parse(
            r#"[{"madde":"x","anlamlarListe":[{"anlam":"► yaşlı (I), genç"}]}]"#,
        )
        .unwrap();
        let m = &old[0].meanings[0];
        assert_eq!(
            redirect_targets(m, m.text.strip_prefix('►').unwrap()),
            ["yaşlı"]
        );
    }

    #[test]
    fn a_synonym_after_the_last_semicolon_keeps_its_own_full_stop_off() {
        // Fix 4: `/gts-yeni` ends its texts with a full stop.
        let ix = crate::dict::Index::load();
        let es = crate::dict::parse(
            r#"[{"madde":"kalem","ozelMi":false,"anlamlarListe":[
                {"anlam":"Bir şey; hoş, güzel.","sozcukTuru":"sıfat"},
                {"anlam":null,"sozcukTuru":"isim","anlamReferans":[{"hedef_madde":"yazar"}]}]}]"#,
        )
        .unwrap();
        let syn = synonyms(&ix, &es);
        assert!(syn.contains(&"hoş".to_string()), "{syn:?}");
        assert!(syn.contains(&"güzel".to_string()), "{syn:?}");
        assert!(syn.contains(&"yazar".to_string()), "{syn:?}");
    }

    #[test]
    fn tdks_antonyms_are_listed_apart_from_the_synonyms() {
        // `iyi`, from the real /gts-yeni answer: yavuz (synonym), kötü (antonym).
        let json = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("fixtures")
                .join("gts-yeni-iyi.json"),
        )
        .unwrap();
        let es = crate::dict::parse(&json).unwrap();
        let ix = crate::dict::Index::load();
        let syn = synonyms(&ix, &es);
        let ant = antonyms(&es, &syn);
        assert!(syn.contains(&"yavuz".to_string()), "{syn:?}");
        assert!(ant.contains(&"kötü".to_string()), "{ant:?}");
        assert!(ant.iter().all(|a| !syn.contains(a)));
        assert!(!syn.contains(&"kötü".to_string()));
    }
}
