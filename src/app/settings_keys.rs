//! The keyboard on the Settings page: Tab and Shift+Tab, or Down and Up, move a focus ring from
//! control to control in the order the page draws them; Space and Enter press the focused switch
//! or button; Left and Right pick the neighbouring choice of a segmented control (theme,
//! backdrop, language), where Space and Enter pick the next one. Escape takes the ring away.
//!
//! The page is drawn by hand, so its controls are not a `settings::Form`; the toolkit's
//! [`Focus`] model holds the order and the focus, and its `draw_ring` draws the ring. Every hit
//! the page registers is a stop: a row added to the page joins the order without being listed
//! here.

use std::hash::{DefaultHasher, Hash, Hasher};

use mdshared_ui::focus::Focus;
use mdshared_ui::gfx::Rect;
use mdshared_ui::keys::KeyName;

use crate::app::Hit;

/// One control of the page as the last frame drew it, in page coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Stop {
    /// What pressing it does; for a segmented control its first choice (`Theme(0)`).
    pub hit: Hit,
    /// Where it is, for scrolling it into view.
    pub rect: Rect,
    /// Where its ring goes (a switch row's ring is round its switch), and the ring's radius.
    pub ring: Rect,
    pub radius: f32,
}

/// What a key did on the Settings page.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// The focus moved to this stop: scroll it into view.
    Moved(Stop),
    /// Press this, as a click on it would.
    Press(Hit),
    /// The key was the page's, and there is nothing more to do but redraw.
    Done,
}

/// The Settings page's keyboard focus.
pub struct SettingsKeys {
    focus: Focus<u64>,
    stops: Vec<Stop>,
}

impl Default for SettingsKeys {
    fn default() -> SettingsKeys {
        SettingsKeys {
            focus: Focus::new_indexed(),
            stops: Vec::new(),
        }
    }
}

/// The stop a hit belongs to: the segments of one control are one stop, named by its first.
/// `None` for what is not a control (the page itself, the scrollbar).
pub fn stop_of(h: &Hit) -> Option<Hit> {
    match h {
        Hit::Theme(_) => Some(Hit::Theme(0)),
        Hit::Backdrop(_) => Some(Hit::Backdrop(0)),
        Hit::Lang(_) => Some(Hit::Lang(0)),
        Hit::Content | Hit::Scrollbar | Hit::Title => None,
        Hit::Alt(inner) => stop_of(inner),
        h => Some(h.clone()),
    }
}

fn id(h: &Hit) -> u64 {
    let mut s = DefaultHasher::new();
    h.hash(&mut s);
    s.finish()
}

/// The choice a segmented stop stands for and the hit for choice `i` of it.
fn segment(h: &Hit, i: usize) -> Option<Hit> {
    match h {
        Hit::Theme(_) => Some(Hit::Theme(i)),
        Hit::Backdrop(_) => Some(Hit::Backdrop(i)),
        Hit::Lang(_) => Some(Hit::Lang(i)),
        _ => None,
    }
}

impl SettingsKeys {
    /// Takes the stops the page drew this frame, in their order.
    pub fn frame(&mut self, stops: Vec<Stop>) {
        self.focus.begin_frame();
        for s in &stops {
            self.focus.add(id(&s.hit));
        }
        self.focus.end_frame();
        self.stops = stops;
    }

    /// The focused stop, ring or not.
    pub fn focused(&self) -> Option<&Stop> {
        let f = self.focus.focused()?;
        self.stops.iter().find(|s| id(&s.hit) == f)
    }

    /// The focused stop, when its ring shows (the keyboard moved it there).
    pub fn ring(&self) -> Option<&Stop> {
        let s = self.focused()?;
        self.focus.ring_visible(id(&s.hit)).then_some(s)
    }

    /// The pointer pressed `h` (or nothing that is a control): the focus goes there, without a
    /// ring, so that Tab goes on from the control last clicked.
    pub fn pressed(&mut self, h: Option<&Hit>) {
        match h.and_then(stop_of) {
            Some(stop) if self.stops.iter().any(|s| s.hit == stop) => {
                self.focus.focus(id(&stop));
            }
            _ => self.focus.pointer_used(),
        }
    }

    /// Puts the focus on `h` from the keyboard (the name field took it with a key).
    pub fn focus_on(&mut self, h: &Hit) {
        if let Some(stop) = stop_of(h) {
            self.focus.focus(id(&stop));
            self.focus.key_used();
        }
    }

    /// Takes the focus and its ring away.
    pub fn blur(&mut self) {
        self.focus.blur();
    }

    /// A key on the Settings page, with no text field holding the keyboard. `choice` says, for
    /// a segmented stop, which choice is picked and how many there are. `None`: the key is not
    /// the page's, and does what it did before.
    pub fn key(
        &mut self,
        key: &KeyName,
        shift: bool,
        choice: impl Fn(&Hit) -> Option<(usize, usize)>,
    ) -> Option<Act> {
        let focused = self.focused().cloned();
        match key {
            KeyName::Tab => self.step(shift),
            KeyName::Down => self.step(false),
            KeyName::Up => self.step(true),
            KeyName::Space | KeyName::Enter => {
                let f = focused?;
                self.focus.key_used();
                Some(match (choice(&f.hit), segment(&f.hit, 0)) {
                    (Some((at, n)), Some(_)) if n > 0 => Act::Press(segment(&f.hit, (at + 1) % n)?),
                    _ => Act::Press(f.hit),
                })
            }
            KeyName::Left | KeyName::Right => {
                let f = focused?;
                let (at, n) = choice(&f.hit)?;
                self.focus.key_used();
                let to = if *key == KeyName::Left {
                    at.checked_sub(1)
                } else {
                    (at + 1 < n).then_some(at + 1)
                };
                Some(match to.and_then(|i| segment(&f.hit, i)) {
                    Some(h) => Act::Press(h),
                    None => Act::Done,
                })
            }
            KeyName::Escape if self.ring().is_some() => {
                self.focus.blur();
                Some(Act::Done)
            }
            _ => None,
        }
    }

    fn step(&mut self, back: bool) -> Option<Act> {
        if !self.focus.tab(back) {
            return None;
        }
        self.focused().cloned().map(Act::Moved)
    }
}

/// The scroll that shows `r` (page coordinates, the page starting at `top` and `view` high) with
/// a margin, moving as little as it can; `scroll` when it is in view already.
pub fn reveal(scroll: f32, top: f32, view: f32, r: Rect) -> f32 {
    const MARGIN: f32 = 12.0;
    let y0 = r.y - top - MARGIN;
    let y1 = r.y + r.h - top + MARGIN;
    if y0 < scroll {
        y0.max(0.0)
    } else if y1 > scroll + view {
        (y1 - view).min(y0.max(0.0))
    } else {
        scroll
    }
}

#[cfg(test)]
mod tests;
