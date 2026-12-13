use achart_core::{ChartId, Timestamp};
use achart_desktop::{Host, PhysicalSize, Preferences, WindowKey};
use achart_draw::Point;
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    WheelDelta, WheelEvent,
};
use achart_draw::theme::{Mode, Theme};

use super::draw::{self, Hit, Surface};
use super::{NOTICE_FOR, Picker, Response, Shown, TIMEOUT, sources};
use crate::test_support::{
    BROKEN_CATALOG_ID, CATALOG_ID, SECOND_CATALOG_ID, broken_catalog_wasm, empty_folder,
    host_with_catalog, second_catalog_wasm,
};

const SECOND: i64 = 1_000_000_000;

struct Setup {
    host: Host,
    preferences: Preferences,
    theme: Theme,
    picker: Picker,
    /// The time of the next step.
    now: i64,
}

fn setup(name: &str) -> Setup {
    setup_with(name, &[], None)
}

/// A picker on a host with the catalog test plugin and the plugins `extra`, opened at the tab
/// of `current`.
fn setup_with(name: &str, extra: &[Vec<u8>], current: Option<&str>) -> Setup {
    let folder = empty_folder(name);
    let mut host = host_with_catalog(&folder);
    for wasm in extra {
        host.load_plugin(wasm, &[]).unwrap();
    }
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut picker = Picker::open(&mut host, &preferences, WindowKey(0), ChartId(1), current);
    assert!(picker.take_changed(), "a new picker draws");
    Setup {
        host,
        preferences,
        theme: Theme::new(Mode::Dark),
        picker,
        now: SECOND,
    }
}

fn surface(theme: &Theme) -> Surface<'_> {
    Surface {
        theme,
        size: PhysicalSize::new(800, 800),
    }
}

fn pressed(key: Key, modifiers: Modifiers) -> Input {
    Input::Key(KeyEvent {
        unmodified: key.clone(),
        key,
        state: KeyState::Pressed,
        modifiers,
    })
}

fn named(key: NamedKey) -> Input {
    pressed(Key::Named(key), Modifiers::NONE)
}

impl Setup {
    /// Steps the picker a quarter of a second after the last step, as the app does.
    fn step(&mut self) {
        self.step_after(SECOND / 4);
    }

    /// Steps twice: the first step after a key holds the query back, and the next sends it.
    fn settle(&mut self) {
        self.step();
        self.step();
    }

    fn step_after(&mut self, nanos: i64) {
        self.now += nanos;
        self.picker
            .step(&mut self.host, &self.preferences, Timestamp(self.now));
    }

    fn input(&mut self, input: &Input) -> Response {
        self.picker.input(
            &mut self.host,
            &self.preferences,
            input,
            surface(&self.theme),
        )
    }

    fn key(&mut self, key: NamedKey) -> Response {
        self.input(&named(key))
    }

    fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            let input = pressed(Key::Character(character.into()), Modifiers::NONE);
            assert_eq!(self.input(&input), Response::Redraw(true), "{character}");
        }
    }

    fn titles(&self) -> Vec<String> {
        let view = self.picker.view();
        view.rows.iter().map(|row| row.entry.id.clone()).collect()
    }

    fn status(&self) -> Option<&'static str> {
        self.picker.view().status.map(|status| status.label)
    }

    fn opened(&mut self) -> super::Picked {
        let response = self.key(NamedKey::Enter);
        let Response::Open(picked) = response else {
            panic!("Enter opened nothing: {response:?}");
        };
        *picked
    }
}

#[test]
fn it_lists_the_sources_with_a_catalog() {
    let folder = empty_folder("picker-sources");
    let mut host = host_with_catalog(&folder);
    assert_eq!(
        sources(&host),
        [CATALOG_ID],
        "not the sample, which has none"
    );
    host.load_plugin(&second_catalog_wasm(), &[]).unwrap();
    assert_eq!(
        sources(&host),
        [CATALOG_ID, SECOND_CATALOG_ID],
        "in id order"
    );
}

#[test]
fn it_pages_by_fifty_as_the_highlight_nears_the_end() {
    let mut setup = setup("picker-pages");
    assert_eq!(setup.status(), Some("Loading"));
    assert_eq!(
        setup.host.open_catalogs().collect::<Vec<_>>(),
        [CATALOG_ID],
        "its catalog started"
    );
    setup.step();
    assert_eq!(setup.titles().len(), 50, "the first page");
    assert_eq!(setup.titles().first().map(String::as_str), Some("SYM000"));
    assert_eq!(setup.status(), None);
    assert!(setup.picker.take_changed(), "the page shows");
    assert!(!setup.picker.take_changed(), "once");

    for _ in 0..39 {
        setup.key(NamedKey::ArrowDown);
    }
    setup.step();
    assert_eq!(setup.titles().len(), 50, "not near the end yet");
    setup.key(NamedKey::ArrowDown);
    assert_eq!(setup.status(), Some("Loading"));
    setup.step();
    assert_eq!(setup.titles().len(), 100, "the second page");
    assert_eq!(setup.picker.view().highlight, 40, "the highlight stays");

    setup.key(NamedKey::End);
    setup.step();
    assert_eq!(setup.titles().len(), 120, "the last page");
    setup.key(NamedKey::End);
    assert_eq!(setup.picker.view().highlight, 119);
    setup.step();
    assert_eq!(setup.titles().len(), 120, "nothing after the last page");
    assert_eq!(setup.status(), None);
}

#[test]
fn the_highlight_stays_in_the_list_and_in_view() {
    let mut setup = setup("picker-moves");
    assert_eq!(setup.key(NamedKey::ArrowDown), Response::Redraw(false));
    setup.step();
    // The app's delivery takes the page's redraw.
    assert!(setup.picker.take_changed());
    assert_eq!(setup.key(NamedKey::ArrowUp), Response::Redraw(false));
    let fit = draw::rows_that_fit(&setup.theme, PhysicalSize::new(800, 800));
    assert_eq!(setup.key(NamedKey::PageDown), Response::Redraw(true));
    assert_eq!(setup.picker.view().highlight, fit);
    assert_eq!(setup.picker.view().top, 1, "the list moved one row");
    setup.key(NamedKey::PageUp);
    assert_eq!(setup.picker.view().highlight, 0);
    assert_eq!(setup.picker.view().top, 0);
    setup.key(NamedKey::Home);
    assert_eq!(setup.picker.view().highlight, 0);

    let wheel = |y| {
        Input::Wheel(WheelEvent {
            point: Point::new(400.0, 300.0),
            delta: WheelDelta::Lines { x: 0.0, y },
            modifiers: Modifiers::NONE,
        })
    };
    assert_eq!(setup.input(&wheel(-1.0)), Response::Redraw(true));
    assert_eq!(setup.picker.view().highlight, 3, "a notch moves three rows");
    setup.input(&wheel(1.0));
    assert_eq!(setup.picker.view().highlight, 0);
    let pixels = Input::Wheel(WheelEvent {
        point: Point::new(400.0, 300.0),
        delta: WheelDelta::Pixels {
            x: 0.0,
            y: -draw::row_height(&setup.theme),
        },
        modifiers: Modifiers::NONE,
    });
    setup.input(&pixels);
    assert_eq!(
        setup.picker.view().highlight,
        3,
        "a row's height of pixels is a notch"
    );
}

#[test]
fn typing_searches_once_a_step_passes_without_a_key() {
    let mut setup = setup("picker-search");
    setup.step();
    setup.type_text("sym1");
    setup.step();
    assert_eq!(setup.titles().len(), 50, "held back while the user types");
    setup.type_text("1");
    setup.step();
    assert_eq!(setup.titles().len(), 50, "still typing");
    assert_eq!(setup.status(), Some("Loading"));
    setup.step();
    let expected: Vec<String> = (110..120).map(|n| format!("SYM{n}")).collect();
    assert_eq!(setup.titles(), expected);
    setup.key(NamedKey::Backspace);
    setup.settle();
    assert_eq!(setup.titles().len(), 20, "SYM100 to SYM119");
    for _ in 0..4 {
        setup.key(NamedKey::Backspace);
    }
    assert_eq!(
        setup.key(NamedKey::Backspace),
        Response::Redraw(false),
        "nothing to delete"
    );
    setup.type_text("zzz");
    setup.settle();
    assert_eq!(setup.status(), Some("No matches"));
}

#[test]
fn the_query_ignores_shortcuts_and_stops_at_its_limit() {
    let mut setup = setup("picker-query");
    let control = Modifiers {
        control: true,
        ..Modifiers::NONE
    };
    let shortcut = pressed(Key::Character("o".into()), control);
    assert_eq!(setup.input(&shortcut), Response::Redraw(false));
    assert_eq!(setup.picker.view().query, "");
    assert_eq!(setup.key(NamedKey::Space), Response::Redraw(true));
    assert_eq!(setup.picker.view().query, " ");
    let long = "a".repeat(255);
    let input = pressed(Key::Character(long), Modifiers::NONE);
    assert_eq!(setup.input(&input), Response::Redraw(true));
    let past = pressed(Key::Character("b".into()), Modifiers::NONE);
    assert_eq!(
        setup.input(&past),
        Response::Redraw(false),
        "256 bytes at most"
    );
    assert_eq!(setup.picker.view().query.len(), 256);
    let released = Input::Key(KeyEvent {
        key: Key::Character("c".into()),
        unmodified: Key::Character("c".into()),
        state: KeyState::Released,
        modifiers: Modifiers::NONE,
    });
    assert_eq!(setup.input(&released), Response::Redraw(false));
}

#[test]
fn a_page_not_answered_in_ten_seconds_is_unavailable() {
    let mut setup = setup("picker-timeout");
    setup.step();
    setup.type_text("silent");
    setup.settle();
    assert_eq!(setup.status(), Some("Loading"));
    setup.step_after(TIMEOUT - 1);
    assert_eq!(setup.status(), Some("Loading"), "not yet");
    setup.step_after(1);
    assert_eq!(setup.status(), Some("Unavailable"));
    assert!(setup.titles().is_empty());

    assert_eq!(
        setup.key(NamedKey::Enter),
        Response::Redraw(true),
        "Enter tries again"
    );
    assert_eq!(setup.status(), Some("Loading"));
}

#[test]
fn a_sources_problem_shows_with_its_message() {
    let mut setup = setup("picker-problems");
    setup.type_text("denied");
    setup.settle();
    assert_eq!(
        setup.picker.view().status,
        Some(Shown {
            label: "Not allowed",
            detail: "no key".into(),
        })
    );
    for _ in 0..6 {
        setup.key(NamedKey::Backspace);
    }
    setup.type_text("down");
    setup.settle();
    assert_eq!(setup.status(), Some("Unavailable"));
}

#[test]
fn an_entry_whose_values_fail_the_schema_cant_be_opened() {
    let mut setup = setup("picker-invalid");
    setup.type_text("bad");
    setup.settle();
    assert!(setup.picker.view().rows.first().unwrap().invalid);
    assert_eq!(setup.key(NamedKey::Enter), Response::Redraw(true));
    assert_eq!(setup.status(), Some("Invalid entry"));
    setup.step();
    setup.step_after(NOTICE_FOR - 1);
    assert_eq!(setup.status(), Some("Invalid entry"), "still showing");
    assert!(!setup.picker.take_changed());
    setup.step_after(1);
    assert_eq!(setup.status(), None, "gone after five seconds");
    assert!(setup.picker.take_changed());
}

#[test]
fn enter_opens_the_highlighted_entry_in_the_chosen_timeframe() {
    let mut setup = setup("picker-open");
    assert_eq!(
        setup.key(NamedKey::Enter),
        Response::Redraw(false),
        "nothing listed yet"
    );
    setup.step();
    setup.key(NamedKey::ArrowDown);
    let picked = setup.opened();
    assert_eq!(picked.plugin, CATALOG_ID);
    assert_eq!(picked.entry.id, "SYM001");
    assert_eq!(picked.timeframe, Some(0), "the first");
    assert_eq!((picked.window, picked.chart), (WindowKey(0), ChartId(1)));

    assert_eq!(setup.key(NamedKey::ArrowRight), Response::Redraw(true));
    assert_eq!(setup.opened().timeframe, Some(1));
    setup.key(NamedKey::ArrowRight);
    assert_eq!(setup.opened().timeframe, Some(0), "round the timeframes");
    setup.key(NamedKey::ArrowLeft);
    assert_eq!(setup.opened().timeframe, Some(1), "and back");
    assert_eq!(setup.key(NamedKey::Escape), Response::Close);
}

#[test]
fn tab_moves_between_sources_and_starts_their_catalogs() {
    let mut setup = setup_with(
        "picker-tabs",
        &[second_catalog_wasm()],
        Some(SECOND_CATALOG_ID),
    );
    assert_eq!(setup.picker.view().source, 1, "the chart's source");
    setup.step();
    assert_eq!(setup.opened().plugin, SECOND_CATALOG_ID);
    setup.type_text("sym05");
    assert_eq!(setup.key(NamedKey::Tab), Response::Redraw(true));
    assert_eq!(setup.picker.view().source, 0, "round to the first");
    assert!(setup.titles().is_empty(), "its own list");
    setup.settle();
    assert_eq!(setup.titles().len(), 10, "the same query");
    assert_eq!(setup.opened().plugin, CATALOG_ID);
    assert_eq!(
        setup.host.open_catalogs().count(),
        2,
        "the first stays open until the picker closes"
    );
    let back = pressed(
        Key::Named(NamedKey::Tab),
        Modifiers {
            shift: true,
            ..Modifiers::NONE
        },
    );
    setup.input(&back);
    assert_eq!(setup.picker.view().source, 1);
}

#[test]
fn one_source_has_nowhere_to_tab() {
    let mut setup = setup("picker-one-tab");
    assert_eq!(setup.key(NamedKey::Tab), Response::Redraw(false));
    assert_eq!(setup.key(NamedKey::Delete), Response::Redraw(false));
}

#[test]
fn a_catalog_that_doesnt_start_says_so() {
    let mut setup = setup_with(
        "picker-broken",
        &[broken_catalog_wasm()],
        Some(BROKEN_CATALOG_ID),
    );
    assert_eq!(setup.picker.view().sources, [BROKEN_CATALOG_ID, CATALOG_ID]);
    assert_eq!(setup.status(), Some("Didn't start"));
    setup.step();
    assert_eq!(setup.status(), Some("Didn't start"), "nothing asked");
    assert_eq!(
        setup.key(NamedKey::Enter),
        Response::Redraw(true),
        "try again"
    );
}

#[test]
fn a_catalog_that_stops_fails_its_page() {
    let mut setup = setup("picker-stopped");
    setup.type_text("silent");
    setup.settle();
    assert_eq!(setup.status(), Some("Loading"));
    setup.host.close_catalogs();
    setup.step();
    assert_eq!(setup.status(), Some("Failed"));
}

#[test]
fn no_sources_says_so() {
    let folder = empty_folder("picker-none");
    let mut host = crate::test_support::host_with_sample(&folder);
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut picker = Picker::open(&mut host, &preferences, WindowKey(0), ChartId(1), None);
    picker.step(&mut host, &preferences, Timestamp(1));
    assert_eq!(
        picker.view().status.map(|status| status.label),
        Some("No sources")
    );
    assert_eq!(host.open_catalogs().count(), 0);
}

#[test]
fn clicks_pick_a_tab_or_a_row_and_close_outside() {
    let mut setup = setup_with("picker-clicks", &[second_catalog_wasm()], None);
    setup.step();
    let drawn = draw::draw(&setup.picker.view(), surface(&setup.theme));
    let centre = |hit| {
        let (rect, _) = drawn.hits.iter().find(|(_, found)| *found == hit).unwrap();
        Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    };
    let corner = |hit| {
        let (rect, _) = drawn.hits.iter().find(|(_, found)| *found == hit).unwrap();
        Point::new(rect.x + 1.0, rect.y + 1.0)
    };
    let click = |point| {
        Input::Pointer(PointerEvent {
            action: PointerAction::Pressed(Button::Primary),
            point,
            modifiers: Modifiers::NONE,
        })
    };
    let (row, tab, panel) = (
        centre(Hit::Row(2)),
        centre(Hit::Source(1)),
        corner(Hit::Panel),
    );
    let Response::Open(picked) = setup.input(&click(row)) else {
        panic!("a click on a row opens it");
    };
    assert_eq!(picked.entry.id, "SYM002");
    assert_eq!(setup.input(&click(panel)), Response::Redraw(false));
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: row,
        modifiers: Modifiers::NONE,
    });
    assert_eq!(setup.input(&moved), Response::Redraw(false));
    assert_eq!(setup.input(&click(tab)), Response::Redraw(true));
    assert_eq!(setup.picker.view().source, 1);
    assert_eq!(setup.input(&click(Point::new(1.0, 1.0))), Response::Close);
}

#[test]
fn left_and_right_go_round_three_timeframes_and_one_doesnt_move() {
    let mut setup = setup("picker-timeframes");
    setup.step();
    let mut three = setup.picker.rows[0].entry.timeframes.clone();
    three.push(three[0].clone());
    setup.picker.rows[0].entry.timeframes = three;
    assert_eq!(setup.key(NamedKey::ArrowLeft), Response::Redraw(true));
    assert_eq!(setup.picker.rows[0].timeframe, 2, "back round to the last");
    setup.key(NamedKey::ArrowRight);
    setup.key(NamedKey::ArrowRight);
    assert_eq!(setup.picker.rows[0].timeframe, 1);
    setup.picker.rows[0].entry.timeframes.truncate(1);
    setup.picker.rows[0].timeframe = 0;
    assert_eq!(setup.key(NamedKey::ArrowRight), Response::Redraw(false));
    assert_eq!(setup.picker.rows[0].timeframe, 0);
}

#[test]
fn tab_goes_round_three_sources_both_ways() {
    let mut setup = setup("picker-three-tabs");
    setup.picker.sources = vec![CATALOG_ID.into(), "test.b".into(), "test.c".into()];
    let back = pressed(
        Key::Named(NamedKey::Tab),
        Modifiers {
            shift: true,
            ..Modifiers::NONE
        },
    );
    setup.input(&back);
    assert_eq!(setup.picker.view().source, 2, "back round to the last");
    setup.input(&back);
    assert_eq!(setup.picker.view().source, 1);
    setup.key(NamedKey::Tab);
    assert_eq!(setup.picker.view().source, 2);
    setup.key(NamedKey::Tab);
    assert_eq!(setup.picker.view().source, 0, "round to the first");
}

#[test]
fn alt_and_meta_keys_dont_type() {
    let mut setup = setup("picker-alt");
    for modifiers in [
        Modifiers {
            alt: true,
            ..Modifiers::NONE
        },
        Modifiers {
            meta: true,
            ..Modifiers::NONE
        },
    ] {
        let input = pressed(Key::Character("a".into()), modifiers);
        assert_eq!(setup.input(&input), Response::Redraw(false));
    }
    assert_eq!(setup.picker.view().query, "");
}

#[test]
fn a_click_on_the_open_tab_keeps_its_list() {
    let mut setup = setup("picker-same-tab");
    setup.step();
    let drawn = draw::draw(&setup.picker.view(), surface(&setup.theme));
    let (rect, _) = drawn
        .hits
        .iter()
        .find(|(_, hit)| *hit == Hit::Source(0))
        .unwrap();
    let click = Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Primary),
        point: Point::new(rect.x + 1.0, rect.y + 1.0),
        modifiers: Modifiers::NONE,
    });
    setup.input(&click);
    assert_eq!(setup.titles().len(), 50, "nothing asked again");
    assert_eq!(setup.status(), None);
}

#[test]
fn a_catalog_that_traps_starts_again_when_the_user_tries_again() {
    let mut setup = setup("picker-trap");
    setup.step();
    setup.type_text("trap");
    setup.settle();
    assert_eq!(setup.status(), Some("Failed"));
    assert_eq!(setup.host.open_catalogs().count(), 0, "the host closed it");
    setup.picker.query = "sym00".into();
    assert_eq!(setup.key(NamedKey::Enter), Response::Redraw(true));
    assert_eq!(setup.status(), Some("Loading"));
    setup.step();
    assert_eq!(setup.host.open_catalogs().collect::<Vec<_>>(), [CATALOG_ID]);
    assert_eq!(
        setup.titles().len(),
        10,
        "a page from the catalog started again"
    );
}
