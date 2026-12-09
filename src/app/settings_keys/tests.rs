use super::*;

fn stop(hit: Hit, y: f32) -> Stop {
    let rect = Rect::new(10.0, y, 300.0, 44.0);
    Stop {
        hit,
        rect,
        ring: rect,
        radius: 5.0,
    }
}

/// The page as it is drawn: theme and language, the switches, a button.
fn page() -> Vec<Stop> {
    vec![
        stop(Hit::Theme(0), 100.0),
        stop(Hit::Lang(0), 150.0),
        stop(Hit::TrayClose, 220.0),
        stop(Hit::TrayMin, 264.0),
        stop(Hit::DbLive, 340.0),
        stop(Hit::DbRefresh, 900.0),
    ]
}

fn keys() -> SettingsKeys {
    let mut k = SettingsKeys::default();
    k.frame(page());
    k
}

/// The theme has 3 choices, System picked; the language 2, Türkçe picked.
fn choice(h: &Hit) -> Option<(usize, usize)> {
    match h {
        Hit::Theme(_) => Some((0, 3)),
        Hit::Lang(_) => Some((1, 2)),
        _ => None,
    }
}

fn moved_to(act: Option<Act>) -> Hit {
    match act {
        Some(Act::Moved(s)) => s.hit,
        other => panic!("not a move: {other:?}"),
    }
}

#[test]
fn tab_visits_the_controls_in_the_order_the_page_draws_them_and_wraps() {
    let mut k = keys();
    assert!(k.focused().is_none());
    let order: Vec<Hit> = (0..7)
        .map(|_| moved_to(k.key(&KeyName::Tab, false, choice)))
        .collect();
    assert_eq!(
        order,
        [
            Hit::Theme(0),
            Hit::Lang(0),
            Hit::TrayClose,
            Hit::TrayMin,
            Hit::DbLive,
            Hit::DbRefresh,
            Hit::Theme(0),
        ]
    );
    // Shift+Tab goes back, round the start to the end.
    assert_eq!(moved_to(k.key(&KeyName::Tab, true, choice)), Hit::DbRefresh);
    assert_eq!(moved_to(k.key(&KeyName::Tab, true, choice)), Hit::DbLive);
    // The ring shows: the keyboard moved it.
    assert_eq!(k.ring().map(|s| s.hit.clone()), Some(Hit::DbLive));
}

#[test]
fn down_and_up_move_as_tab_and_shift_tab_do() {
    let mut k = keys();
    assert_eq!(
        moved_to(k.key(&KeyName::Down, false, choice)),
        Hit::Theme(0)
    );
    assert_eq!(moved_to(k.key(&KeyName::Down, false, choice)), Hit::Lang(0));
    assert_eq!(moved_to(k.key(&KeyName::Up, false, choice)), Hit::Theme(0));
    // From nothing, Up starts at the bottom.
    let mut k = keys();
    assert_eq!(moved_to(k.key(&KeyName::Up, false, choice)), Hit::DbRefresh);
}

#[test]
fn the_segments_of_a_control_are_one_stop() {
    assert_eq!(stop_of(&Hit::Theme(2)), Some(Hit::Theme(0)));
    assert_eq!(stop_of(&Hit::Lang(1)), Some(Hit::Lang(0)));
    assert_eq!(stop_of(&Hit::Backdrop(1)), Some(Hit::Backdrop(0)));
    assert_eq!(
        stop_of(&Hit::Alt(Box::new(Hit::TrayMin))),
        Some(Hit::TrayMin)
    );
    assert_eq!(stop_of(&Hit::Content), None);
    assert_eq!(stop_of(&Hit::Scrollbar), None);
    assert_eq!(stop_of(&Hit::DbLive), Some(Hit::DbLive));
}

#[test]
fn space_and_enter_press_the_focused_switch_or_button() {
    let mut k = keys();
    // Nothing focused: the keys are not the page's.
    assert_eq!(k.key(&KeyName::Space, false, choice), None);
    assert_eq!(k.key(&KeyName::Enter, false, choice), None);
    for _ in 0..3 {
        k.key(&KeyName::Tab, false, choice);
    }
    assert_eq!(
        k.key(&KeyName::Space, false, choice),
        Some(Act::Press(Hit::TrayClose))
    );
    assert_eq!(
        k.key(&KeyName::Enter, false, choice),
        Some(Act::Press(Hit::TrayClose))
    );
    k.key(&KeyName::Tab, true, choice);
    k.key(&KeyName::Tab, true, choice);
    // On a segmented control they pick the next choice, round the end.
    assert_eq!(
        k.key(&KeyName::Space, false, choice),
        Some(Act::Press(Hit::Theme(1)))
    );
    k.key(&KeyName::Tab, false, choice);
    assert_eq!(
        k.key(&KeyName::Enter, false, choice),
        Some(Act::Press(Hit::Lang(0)))
    );
}

#[test]
fn left_and_right_pick_the_neighbouring_choice_and_stop_at_the_ends() {
    let mut k = keys();
    k.key(&KeyName::Tab, false, choice);
    assert_eq!(
        k.key(&KeyName::Right, false, choice),
        Some(Act::Press(Hit::Theme(1)))
    );
    // System is the first: Left has nowhere to go, and the key is still the page's.
    assert_eq!(k.key(&KeyName::Left, false, choice), Some(Act::Done));
    k.key(&KeyName::Tab, false, choice);
    assert_eq!(
        k.key(&KeyName::Left, false, choice),
        Some(Act::Press(Hit::Lang(0)))
    );
    assert_eq!(k.key(&KeyName::Right, false, choice), Some(Act::Done));
    // A switch has no choices: Left and Right are not the page's.
    k.key(&KeyName::Tab, false, choice);
    assert_eq!(k.key(&KeyName::Right, false, choice), None);
}

#[test]
fn a_click_focuses_without_a_ring_and_tab_goes_on_from_it() {
    let mut k = keys();
    k.pressed(Some(&Hit::TrayMin));
    assert_eq!(k.focused().map(|s| s.hit.clone()), Some(Hit::TrayMin));
    assert!(k.ring().is_none());
    assert_eq!(moved_to(k.key(&KeyName::Tab, false, choice)), Hit::DbLive);
    assert!(k.ring().is_some());
    // A press on a segment focuses its control.
    k.pressed(Some(&Hit::Theme(2)));
    assert_eq!(k.focused().map(|s| s.hit.clone()), Some(Hit::Theme(0)));
    // A press on the page hides the ring and keeps the focus.
    k.key(&KeyName::Tab, false, choice);
    k.pressed(Some(&Hit::Content));
    assert!(k.ring().is_none());
    assert_eq!(k.focused().map(|s| s.hit.clone()), Some(Hit::Lang(0)));
}

#[test]
fn escape_takes_the_ring_away_and_is_not_the_pages_without_one() {
    let mut k = keys();
    assert_eq!(k.key(&KeyName::Escape, false, choice), None);
    k.key(&KeyName::Tab, false, choice);
    assert_eq!(k.key(&KeyName::Escape, false, choice), Some(Act::Done));
    assert!(k.focused().is_none());
    assert_eq!(k.key(&KeyName::Escape, false, choice), None);
}

#[test]
fn a_control_that_goes_away_hands_the_focus_to_the_one_after_it() {
    let mut k = keys();
    for _ in 0..4 {
        k.key(&KeyName::Tab, false, choice);
    }
    assert_eq!(k.focused().map(|s| s.hit.clone()), Some(Hit::TrayMin));
    // No tray any more: the minimise switch is not drawn as a control.
    let mut stops = page();
    stops.retain(|s| s.hit != Hit::TrayMin);
    k.frame(stops);
    assert_eq!(k.focused().map(|s| s.hit.clone()), Some(Hit::DbLive));
}

#[test]
fn a_row_the_page_adds_joins_the_order_where_it_is_drawn() {
    let mut k = keys();
    let mut stops = page();
    stops.insert(4, stop(Hit::LookupKey, 300.0));
    k.frame(stops);
    k.pressed(Some(&Hit::TrayMin));
    assert_eq!(
        moved_to(k.key(&KeyName::Tab, false, choice)),
        Hit::LookupKey
    );
}

#[test]
fn an_empty_page_leaves_tab_alone() {
    let mut k = SettingsKeys::default();
    k.frame(Vec::new());
    assert_eq!(k.key(&KeyName::Tab, false, choice), None);
    assert_eq!(k.key(&KeyName::Down, false, choice), None);
}

#[test]
fn the_focused_control_is_scrolled_into_view_as_little_as_it_can() {
    // The page starts at 100 and is 400 high.
    let r = |y: f32| Rect::new(0.0, y, 10.0, 40.0);
    // In view: the scroll stays.
    assert_eq!(reveal(0.0, 100.0, 400.0, r(200.0)), 0.0);
    // Below: just enough to show it and the margin under it.
    assert_eq!(
        reveal(0.0, 100.0, 400.0, r(600.0)),
        600.0 + 40.0 + 12.0 - 100.0 - 400.0
    );
    // Above: its top, with the margin, at the page's top.
    assert_eq!(reveal(300.0, 100.0, 400.0, r(250.0)), 250.0 - 100.0 - 12.0);
    // Never above the start.
    assert_eq!(reveal(50.0, 100.0, 400.0, r(105.0)), 0.0);
}
