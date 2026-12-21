use achart_core::NodeError;
use achart_core::{ChartId, Timestamp};
use achart_desktop::{CatalogRestart, Host, LogicalSize, Preferences, WindowKey};
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    WheelDelta, WheelEvent,
};
use achart_draw::theme::{Mode, Theme};
use achart_draw::{Command, Point};
use achart_host::manifest::Permission;
use achart_host::settings_schema::ToSchema;

use super::draw::{self, Hit, Surface};
use super::{
    Failure, MAX_PINNED_STARTED, NOTICE_FOR, PICKER_STATE, PINNED, Picker, Response, Shown,
    TIMEOUT, plain, read_pins, sources, unpin,
};
use crate::bundled::SAMPLE_SOURCE;
use crate::test_support::{
    BROKEN_CATALOG_ID, CATALOG_ID, SECOND_CATALOG_ID, broken_catalog_wasm, empty_folder,
    hand_empty_preferences, host_with_catalog, numbered_catalog_wasm, second_catalog_wasm,
};

const SECOND: i64 = 1_000_000_000;

struct Setup {
    host: Host,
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
    setup_pinned(name, extra, current, &[])
}

/// As [`setup_with`], with `pins` pinned in the preferences before the picker opens.
fn setup_pinned(name: &str, extra: &[Vec<u8>], current: Option<&str>, pins: &[&str]) -> Setup {
    let folder = empty_folder(name);
    let mut host = host_with_catalog(&folder);
    for wasm in extra {
        host.load_plugin(wasm, &[]).unwrap();
    }
    let mut preferences = Preferences::empty(folder.join("preferences.toml"));
    if !pins.is_empty() {
        preferences
            .set_app_value(&PICKER_STATE.to_schema(), PINNED, pins.join(" "))
            .unwrap();
    }
    host.set_preferences(preferences);
    let mut picker = Picker::open(&mut host, WindowKey(0), ChartId(1), current);
    assert!(picker.take_changed(), "a new picker draws");
    Setup {
        host,
        theme: Theme::new(Mode::Dark),
        picker,
        now: SECOND,
    }
}

fn surface(theme: &Theme) -> Surface<'_> {
    Surface {
        theme,
        size: LogicalSize::new(800, 800),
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

/// A press of `button` at `point`.
fn click_with(button: Button, point: Point) -> Input {
    Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(button),
        point,
        modifiers: Modifiers::NONE,
    })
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
        self.picker.step(&mut self.host, Timestamp(self.now));
    }

    fn input(&mut self, input: &Input) -> Response {
        self.picker
            .input(&mut self.host, input, surface(&self.theme))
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

    fn sources(&self) -> Vec<String> {
        let view = self.picker.view();
        view.tabs.iter().map(|tab| tab.plugin.clone()).collect()
    }

    /// Pins or unpins the tab the user is on, as the app's `pin` command does.
    fn pin(&mut self) -> bool {
        self.picker.toggle_pin(&mut self.host)
    }

    /// The middle of where a click hits `hit`, in the picker as it's drawn now.
    fn point_of(&self, hit: Hit) -> Point {
        let drawn = draw::draw(&self.picker.view(), surface(&self.theme));
        let (rect, _) = drawn
            .hits
            .iter()
            .find(|(_, found)| *found == hit)
            .unwrap_or_else(|| panic!("{hit:?} isn't drawn"));
        Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }

    /// The preferences the host holds.
    fn preferences(&self) -> &Preferences {
        self.host.preferences().unwrap()
    }

    /// The preferences the host holds, to change.
    fn preferences_mut(&mut self) -> &mut Preferences {
        self.host.preferences_mut().unwrap()
    }

    /// The pins as the preferences file holds them, read back from it.
    fn saved_pins(&self) -> Vec<String> {
        read_pins(&Preferences::open(self.preferences().path()).unwrap())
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
    let fit = draw::rows_that_fit(&setup.theme, LogicalSize::new(800, 800));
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
fn moving_to_a_tab_that_isnt_there_changes_nothing() {
    let mut setup = setup("picker-no-such-tab");
    let tabs = setup.picker.view().tabs.len();
    setup.picker.take_changed();
    setup.picker.switch_to(&mut setup.host, tabs);
    assert_eq!(setup.picker.view().source, 0, "still on the first tab");
    assert!(!setup.picker.take_changed(), "nothing to draw again");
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
    assert_eq!(setup.sources(), [BROKEN_CATALOG_ID, CATALOG_ID]);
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
    hand_empty_preferences(&mut host, &folder);
    let mut picker = Picker::open(&mut host, WindowKey(0), ChartId(1), None);
    picker.step(&mut host, Timestamp(1));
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
    let mut three = setup.picker.tabs[0].rows[0].entry.timeframes.clone();
    three.push(three[0].clone());
    setup.picker.tabs[0].rows[0].entry.timeframes = three;
    assert_eq!(setup.key(NamedKey::ArrowLeft), Response::Redraw(true));
    assert_eq!(
        setup.picker.tabs[0].rows[0].timeframe, 2,
        "back round to the last"
    );
    setup.key(NamedKey::ArrowRight);
    setup.key(NamedKey::ArrowRight);
    assert_eq!(setup.picker.tabs[0].rows[0].timeframe, 1);
    setup.picker.tabs[0].rows[0].entry.timeframes.truncate(1);
    setup.picker.tabs[0].rows[0].timeframe = 0;
    assert_eq!(setup.key(NamedKey::ArrowRight), Response::Redraw(false));
    assert_eq!(setup.picker.tabs[0].rows[0].timeframe, 0);
}

#[test]
fn tab_goes_round_three_sources_both_ways() {
    let mut setup = setup("picker-three-tabs");
    for plugin in ["test.b", "test.c"] {
        setup
            .picker
            .tabs
            .push(super::Tab::new(false, plugin.into()));
    }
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

#[test]
fn pinned_sources_come_first_and_their_first_pages_load() {
    let mut setup = setup_pinned(
        "picker-pinned-open",
        &[second_catalog_wasm()],
        Some(CATALOG_ID),
        &[SECOND_CATALOG_ID, "test.not-loaded"],
    );
    assert_eq!(
        setup.sources(),
        [SECOND_CATALOG_ID, CATALOG_ID],
        "pinned first"
    );
    assert_eq!(
        setup.picker.view().pinned,
        1,
        "a pin that isn't loaded has no tab"
    );
    assert_eq!(setup.picker.view().source, 1, "at the chart's source");
    assert_eq!(
        setup.host.open_catalogs().collect::<Vec<_>>(),
        [CATALOG_ID, SECOND_CATALOG_ID],
        "the chart's source and the pinned one started"
    );
    setup.step();
    assert_eq!(setup.titles().len(), 50, "the chart's source's first page");
    assert_eq!(setup.picker.tabs[0].rows.len(), 50, "and the pinned one's");
    setup.key(NamedKey::Tab);
    assert_eq!(setup.picker.view().source, 0);
    assert_eq!(setup.titles().len(), 50, "its page shows at once");
    assert_eq!(setup.status(), None, "nothing asked again");
}

#[test]
fn a_pinned_tab_is_asked_for_the_query_when_the_user_moves_to_it() {
    let mut setup = setup_pinned(
        "picker-pinned-query",
        &[second_catalog_wasm()],
        Some(CATALOG_ID),
        &[SECOND_CATALOG_ID],
    );
    setup.step();
    setup.type_text("sym05");
    setup.settle();
    assert_eq!(setup.titles().len(), 10);
    setup.key(NamedKey::Tab);
    assert_eq!(setup.status(), Some("Loading"), "its page was for no query");
    setup.step();
    assert_eq!(setup.titles().len(), 10, "the same query");
}

#[test]
fn opening_on_a_pinned_source_starts_it_once() {
    let setup = setup_pinned("picker-pinned-current", &[], None, &[CATALOG_ID]);
    assert_eq!(setup.picker.view().pinned, 1);
    assert_eq!(setup.host.open_catalogs().collect::<Vec<_>>(), [CATALOG_ID]);
    assert_eq!(setup.status(), Some("Loading"));
}

#[test]
fn a_source_not_pinned_doesnt_start_until_the_user_moves_to_it() {
    let setup = setup_with("picker-unpinned", &[second_catalog_wasm()], None);
    assert_eq!(
        setup.host.open_catalogs().collect::<Vec<_>>(),
        [CATALOG_ID],
        "only the tab it opened on"
    );
}

#[test]
fn pinning_moves_the_tab_and_saves_the_pins() {
    let mut setup = setup_with(
        "picker-pin-key",
        &[second_catalog_wasm()],
        Some(SECOND_CATALOG_ID),
    );
    assert_eq!(setup.sources(), [CATALOG_ID, SECOND_CATALOG_ID]);
    assert!(setup.pin());
    assert_eq!(
        setup.sources(),
        [SECOND_CATALOG_ID, CATALOG_ID],
        "moved first"
    );
    assert_eq!(setup.picker.view().pinned, 1);
    assert_eq!(setup.picker.view().source, 0, "the user stays on it");
    assert_eq!(setup.saved_pins(), [SECOND_CATALOG_ID]);

    setup.key(NamedKey::Tab);
    setup.pin();
    assert_eq!(
        setup.sources(),
        [SECOND_CATALOG_ID, CATALOG_ID],
        "after the first pin"
    );
    assert_eq!(setup.picker.view().pinned, 2);
    assert_eq!(setup.picker.view().source, 1);
    assert_eq!(
        setup.saved_pins(),
        [SECOND_CATALOG_ID, CATALOG_ID],
        "in pin order"
    );

    setup.key(NamedKey::Tab);
    setup.pin();
    assert_eq!(
        setup.sources(),
        [CATALOG_ID, SECOND_CATALOG_ID],
        "back among the rest"
    );
    assert_eq!(setup.picker.view().pinned, 1);
    assert_eq!(setup.picker.view().source, 1, "still on the one unpinned");
    assert_eq!(setup.saved_pins(), [CATALOG_ID]);
}

#[test]
fn a_bundled_source_can_be_pinned_and_pins_keep_what_isnt_loaded() {
    let mut setup = setup_pinned("picker-pin-keep", &[], None, &["test.not-loaded"]);
    setup.picker.tabs[0].plugin = SAMPLE_SOURCE.into();
    setup.picker.tabs[0].bundled = true;
    setup.pin();
    assert_eq!(setup.saved_pins(), ["test.not-loaded", SAMPLE_SOURCE]);
    setup.pin();
    assert_eq!(
        setup.saved_pins(),
        ["test.not-loaded"],
        "only the one unpinned goes"
    );
}

#[test]
fn pins_read_once_each_and_in_order() {
    let folder = empty_folder("picker-pins-read");
    let mut preferences = Preferences::empty(folder.join("preferences.toml"));
    assert!(read_pins(&preferences).is_empty(), "none by default");
    preferences
        .set_app_value(&PICKER_STATE.to_schema(), PINNED, " b  a b ")
        .unwrap();
    assert_eq!(read_pins(&preferences), ["b", "a"]);
}

#[test]
fn a_pin_that_cant_be_saved_changes_nothing_and_says_so() {
    let mut setup = setup("picker-pin-fails");
    // A folder where the preferences file should be can't be read or written over.
    std::fs::create_dir_all(setup.preferences().path()).unwrap();
    assert!(setup.pin());
    assert_eq!(setup.picker.view().pinned, 0);
    assert_eq!(setup.status(), Some("Not saved"));
}

#[test]
fn a_refusal_names_what_the_source_needs_and_enter_reviews_its_grants() {
    let mut setup = setup("picker-review");
    setup.type_text("refused");
    setup.settle();
    assert_eq!(
        setup.picker.view().status,
        Some(Shown {
            label: "Needs storage",
            detail: "no storage".into(),
        }),
        "the host refused the catalog its store"
    );
    assert!(setup.picker.view().review);
    assert_eq!(
        setup.key(NamedKey::Enter),
        Response::Review(CATALOG_ID.into())
    );
    assert_eq!(
        setup.picker.view().query,
        "refused",
        "the picker keeps its state"
    );
    assert_eq!(setup.status(), Some("Needs storage"));

    let review = setup.point_of(Hit::Review);
    assert_eq!(
        setup.input(&click_with(Button::Primary, review)),
        Response::Review(CATALOG_ID.into())
    );
}

#[test]
fn a_denied_with_no_refusal_is_not_allowed_with_no_review() {
    let mut setup = setup("picker-denied-no-refusal");
    setup.type_text("denied");
    setup.settle();
    assert_eq!(setup.status(), Some("Not allowed"), "the source's own word");
    assert!(!setup.picker.view().review);
    let drawn = draw::draw(&setup.picker.view(), surface(&setup.theme));
    assert!(drawn.hits.iter().all(|(_, hit)| *hit != Hit::Review));
    assert_eq!(
        setup.key(NamedKey::Enter),
        Response::Redraw(true),
        "Enter tries again"
    );
    assert_eq!(setup.status(), Some("Loading"));
}

#[test]
fn a_bundled_source_that_was_refused_gets_no_review() {
    let mut setup = setup("picker-review-bundled");
    setup.picker.tabs[0].bundled = true;
    setup.type_text("refused");
    setup.settle();
    assert_eq!(setup.status(), Some("Needs storage"));
    assert!(!setup.picker.view().review);
    let drawn = draw::draw(&setup.picker.view(), surface(&setup.theme));
    assert!(drawn.hits.iter().all(|(_, hit)| *hit != Hit::Review));
    assert_eq!(
        setup.key(NamedKey::Enter),
        Response::Redraw(true),
        "Enter tries again"
    );
    assert_eq!(setup.status(), Some("Loading"));
}

#[test]
fn other_problems_offer_no_review() {
    let mut setup = setup("picker-review-other");
    setup.type_text("down");
    setup.settle();
    assert_eq!(setup.status(), Some("Unavailable"));
    assert!(!setup.picker.view().review, "Unavailable has no Review");
    assert_eq!(
        setup.key(NamedKey::Enter),
        Response::Redraw(true),
        "Enter tries again"
    );
    assert_eq!(setup.status(), Some("Loading"));
}

#[test]
fn a_notice_on_a_refused_line_keeps_review() {
    let mut setup = setup("picker-review-notice");
    setup.type_text("refused");
    setup.settle();
    setup.picker.notice("Can't review");
    assert_eq!(setup.status(), Some("Can't review"));
    assert!(
        setup.picker.view().review,
        "the control stays beside the notice"
    );
    assert_eq!(
        setup.key(NamedKey::Enter),
        Response::Review(CATALOG_ID.into()),
        "Enter reviews, as the line shows"
    );
}

#[test]
fn enter_opens_the_highlighted_row_even_when_a_later_page_is_denied() {
    let mut setup = setup("picker-rows-denied");
    setup.type_text("paged-denied");
    setup.settle();
    assert_eq!(setup.titles().len(), 50, "the first page");
    setup.key(NamedKey::End);
    setup.step();
    assert_eq!(
        setup.status(),
        Some("Not allowed"),
        "the next page was denied"
    );
    assert_eq!(setup.titles().len(), 50, "the rows stay");
    assert_eq!(setup.opened().entry.id, "SYM049", "Enter opens the row");
    let row = setup.point_of(Hit::Row(setup.picker.view().top));
    let Response::Open(_) = setup.input(&click_with(Button::Primary, row)) else {
        panic!("a click on a row opens it");
    };
}

#[test]
fn the_label_alone_doesnt_offer_review() {
    let mut setup = setup("picker-denied-label");
    setup.picker.tabs[0].problem = Some(Failure::new("Needs storage"));
    assert!(
        !setup.picker.view().review,
        "the refusal decides, not the label"
    );
}

#[test]
fn a_secondary_click_on_a_tab_pins_it() {
    let mut setup = setup_with("picker-pin-click", &[second_catalog_wasm()], None);
    let second = setup.point_of(Hit::Source(1));
    assert_eq!(
        setup.input(&click_with(Button::Secondary, second)),
        Response::Redraw(true)
    );
    assert_eq!(setup.saved_pins(), [SECOND_CATALOG_ID]);
    assert_eq!(setup.sources(), [SECOND_CATALOG_ID, CATALOG_ID]);
    assert_eq!(
        setup.picker.view().source,
        1,
        "the user stays on the tab they were on"
    );
    let row = setup.point_of(Hit::Panel);
    assert_eq!(
        setup.input(&click_with(Button::Secondary, row)),
        Response::Redraw(false),
        "elsewhere on the picker it does nothing"
    );
    assert_eq!(
        setup.input(&click_with(Button::Secondary, Point::new(1.0, 1.0))),
        Response::Close
    );
}

#[test]
fn only_the_first_pinned_catalogs_start_with_the_picker() {
    let extra: Vec<Vec<u8>> = (3..=7).map(numbered_catalog_wasm).collect();
    let pins = [
        "test.catalog-3",
        "test.catalog-4",
        "test.catalog-5",
        "test.catalog-6",
        "test.catalog-7",
    ];
    assert_eq!(pins.len(), MAX_PINNED_STARTED + 1);
    let setup = setup_pinned("picker-pin-cap", &extra, Some(CATALOG_ID), &pins);
    let open: Vec<&str> = setup.host.open_catalogs().collect();
    assert_eq!(
        open,
        [
            CATALOG_ID,
            "test.catalog-3",
            "test.catalog-4",
            "test.catalog-5",
            "test.catalog-6"
        ],
        "the chart's source and the first four pins"
    );
}

#[test]
fn a_catalog_started_again_with_new_grants_is_asked_for_the_first_page() {
    let mut setup = setup_with("picker-regranted", &[second_catalog_wasm()], None);
    setup.type_text("refused");
    setup.settle();
    assert_eq!(setup.status(), Some("Needs storage"));
    let regranted = setup
        .host
        .set_approval(CATALOG_ID, &[Permission::Storage])
        .unwrap();
    assert_eq!(regranted.catalog, CatalogRestart::Restarted);
    setup.picker.regranted(CATALOG_ID, &regranted.catalog);
    assert!(setup.picker.take_changed(), "the line changes");
    assert_eq!(setup.status(), Some("Loading"), "no Restart to apply");
    assert!(!setup.picker.view().review);
    setup.step();
    assert_eq!(setup.titles().len(), 50, "the first page, with storage");
    assert_eq!(setup.status(), None);
    assert!(
        setup
            .host
            .catalog_refused_permissions(CATALOG_ID)
            .is_empty(),
        "nothing refused"
    );

    setup.key(NamedKey::Tab);
    setup.settle();
    assert_eq!(
        setup.sources()[setup.picker.view().source],
        SECOND_CATALOG_ID
    );
    assert_eq!(
        setup.status(),
        Some("Needs storage"),
        "another source keeps its grants"
    );
}

#[test]
fn a_catalog_that_doesnt_start_again_says_so() {
    let mut setup = setup("picker-regrant-failed");
    setup.type_text("refused");
    setup.settle();
    let failed = CatalogRestart::Failed(NodeError {
        message: "no start".into(),
    });
    setup.picker.regranted(CATALOG_ID, &failed);
    assert_eq!(setup.status(), Some("Didn't start"));
    assert!(!setup.picker.view().review);
    assert!(setup.picker.take_changed());
    setup.picker.regranted(CATALOG_ID, &CatalogRestart::NotOpen);
    assert!(
        !setup.picker.take_changed(),
        "no catalog started, so nothing changes"
    );
}

#[test]
fn a_sources_message_shows_on_one_line_in_its_own_order() {
    let mut setup = setup("picker-wide-message");
    setup.type_text("wide-denied");
    setup.settle();
    // As the line of a refused source, so Review sits at its end.
    if let Some(problem) = &mut setup.picker.tabs[0].problem {
        problem.refused = true;
        problem.shown.label = "Needs storage";
    }
    let status = setup.picker.view().status.unwrap();
    assert_eq!(status.label, "Needs storage");
    assert_eq!(
        status.detail,
        format!("{} key", "\u{FF37}".repeat(50)),
        "the overrides, isolates, line break and control character are gone"
    );
    let drawn = draw::draw(&setup.picker.view(), surface(&setup.theme));
    let review = setup.point_of(Hit::Review);
    let clip = drawn
        .commands
        .iter()
        .find_map(|command| {
            match command {
            Command::Clip { rect, commands, .. }
                if commands.iter().any(|inner| {
                    matches!(inner, Command::Text { content, .. } if content.contains('\u{FF37}'))
                }) =>
            {
                Some(*rect)
            }
            Command::Clip { .. }
            | Command::Text { .. }
            | Command::FillRects { .. }
            | Command::Shadow { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. } => None,
        }
        })
        .unwrap();
    assert!(
        clip.x + clip.width < review.x,
        "the message's clip {clip:?} ends before Review at {review:?}"
    );
}

#[test]
fn plain_takes_out_what_would_change_how_the_line_reads() {
    assert_eq!(plain("no key"), "no key", "plain words stay");
    assert_eq!(
        plain("\u{FF37}\u{0645}\u{1F511}"),
        "\u{FF37}\u{0645}\u{1F511}",
        "wide, right-to-left and emoji letters stay"
    );
    assert_eq!(
        plain("a\nb\rc\td"),
        "a b c d",
        "breaks and tabs become spaces"
    );
    assert_eq!(plain("a\u{7}b\u{85}c\u{0}"), "abc", "control characters go");
    for mark in [
        '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}',
        '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
    ] {
        assert_eq!(
            plain(&format!("a{mark}b")),
            "ab",
            "{:X} goes",
            u32::from(mark)
        );
    }
    assert_eq!(
        plain("a\u{2029}b\u{200D}c"),
        "a\u{2029}b\u{200D}c",
        "only the listed marks go"
    );
}

#[test]
fn removing_a_plugin_takes_its_pin_out() {
    let mut setup = setup_pinned(
        "picker-unpin-removed",
        &[second_catalog_wasm()],
        None,
        &[CATALOG_ID, SECOND_CATALOG_ID],
    );
    assert_eq!(setup.picker.view().pinned, 2);
    unpin(setup.preferences_mut(), CATALOG_ID).unwrap();
    assert_eq!(
        setup.saved_pins(),
        [SECOND_CATALOG_ID],
        "the file loses the pin"
    );
    setup.picker.reload_pins(setup.host.preferences().unwrap());
    assert!(setup.picker.take_changed(), "the tabs redraw");
    assert_eq!(
        setup.picker.view().pinned,
        1,
        "the open picker loses it too"
    );
    assert_eq!(
        setup.sources(),
        [SECOND_CATALOG_ID, CATALOG_ID],
        "in their new order"
    );

    unpin(setup.preferences_mut(), SECOND_CATALOG_ID).unwrap();
    assert!(setup.saved_pins().is_empty(), "the last pin goes");
    std::fs::remove_file(setup.preferences().path()).unwrap();
    unpin(setup.preferences_mut(), CATALOG_ID).unwrap();
    assert!(
        !setup.preferences().path().exists(),
        "a plugin that isn't pinned writes nothing"
    );
}

/// A picker without its screen, for the palette, on a host with the catalog test plugin and the
/// plugins `extra`, with `pins` pinned.
fn closed_with(name: &str, extra: &[Vec<u8>], pins: &[&str]) -> Setup {
    let folder = empty_folder(name);
    let mut host = host_with_catalog(&folder);
    for wasm in extra {
        host.load_plugin(wasm, &[]).unwrap();
    }
    let mut preferences = Preferences::empty(folder.join("preferences.toml"));
    if !pins.is_empty() {
        preferences
            .set_app_value(&PICKER_STATE.to_schema(), PINNED, pins.join(" "))
            .unwrap();
    }
    host.set_preferences(preferences);
    let mut picker = Picker::catalogs_only(&host, WindowKey(0), ChartId(1));
    assert!(!picker.take_changed(), "nothing to draw yet");
    Setup {
        host,
        theme: Theme::new(Mode::Dark),
        picker,
        now: SECOND,
    }
}

impl Setup {
    /// The ids of the entries listed for the query, with their sources.
    fn listed(&self) -> Vec<(String, String)> {
        self.picker
            .listed()
            .map(|(plugin, _, row)| (plugin.to_owned(), row.entry.id.clone()))
            .collect()
    }

    fn ask(&mut self, query: &str, plugins: &[&str]) {
        let plugins: Vec<String> = plugins.iter().map(|&plugin| plugin.to_owned()).collect();
        self.picker.ask(&mut self.host, query, &plugins);
    }
}

#[test]
fn a_closed_picker_starts_no_catalog() {
    let setup = closed_with("picker-closed", &[], &[]);
    assert_eq!(setup.sources(), [CATALOG_ID], "a tab for each source");
    assert_eq!(setup.host.open_catalogs().count(), 0);
    assert!(setup.picker.loading().is_empty());
    assert!(setup.listed().is_empty());
}

#[test]
fn it_opens_with_the_charts_source_and_the_pins() {
    let extra = [second_catalog_wasm(), numbered_catalog_wasm(3)];
    let setup = closed_with("picker-opening", &extra, &[&numbered_id(3)]);
    let third = numbered_id(3);
    assert_eq!(
        setup.picker.opening_sources(Some(SECOND_CATALOG_ID)),
        [third.clone(), SECOND_CATALOG_ID.to_owned()],
        "the pins first, then the chart's"
    );
    assert_eq!(
        setup.picker.opening_sources(None),
        std::slice::from_ref(&third),
        "with no source of its own, the first tab, which is pinned"
    );
    assert_eq!(setup.picker.opening_sources(Some("not.a.source")), [third],);
    let unpinned = closed_with("picker-opening-unpinned", &[second_catalog_wasm()], &[]);
    assert_eq!(
        unpinned.picker.opening_sources(Some(SECOND_CATALOG_ID)),
        [SECOND_CATALOG_ID],
        "only the chart's"
    );
    assert_eq!(unpinned.picker.opening_sources(None), [CATALOG_ID]);
}

/// The id of [`numbered_catalog_wasm`]'s plugin.
fn numbered_id(n: u8) -> String {
    format!("test.catalog-{n}")
}

#[test]
fn asking_starts_the_catalogs_named_and_lists_their_entries_for_the_query() {
    let mut setup = closed_with("picker-ask", &[second_catalog_wasm()], &[]);
    setup.ask("sym00", &[CATALOG_ID]);
    assert!(setup.picker.take_changed());
    assert_eq!(setup.host.open_catalogs().collect::<Vec<_>>(), [CATALOG_ID]);
    assert_eq!(setup.picker.loading(), [CATALOG_ID]);
    setup.step();
    assert_eq!(
        setup.picker.loading(),
        [CATALOG_ID],
        "held back while typing"
    );
    setup.step();
    assert!(setup.picker.loading().is_empty(), "answered");
    let listed = setup.listed();
    assert_eq!(listed.len(), 10, "SYM000 to SYM009");
    assert!(listed.iter().all(|(plugin, _)| plugin == CATALOG_ID));

    setup.ask("sym01", &[CATALOG_ID]);
    assert_eq!(setup.host.open_catalogs().count(), 1, "started once");
    assert!(
        setup.listed().is_empty(),
        "the old list is for another query"
    );
    setup.settle();
    assert_eq!(setup.listed().first().unwrap().1, "SYM010");

    setup.ask("sym02", &[SECOND_CATALOG_ID]);
    setup.settle();
    assert!(
        setup
            .listed()
            .iter()
            .all(|(plugin, _)| plugin == SECOND_CATALOG_ID),
        "the catalog not asked keeps a list for another query, which is left out"
    );
}

#[test]
fn asking_a_started_catalog_drops_its_problem_and_asks_again() {
    let mut setup = closed_with("picker-ask-again", &[], &[]);
    setup.ask("down", &[CATALOG_ID]);
    setup.settle();
    assert_eq!(setup.status(), Some("Unavailable"));
    setup.ask("sym119", &[CATALOG_ID]);
    assert_eq!(setup.status(), Some("Loading"), "the problem went");
    setup.settle();
    assert_eq!(
        setup.listed(),
        [(CATALOG_ID.to_owned(), "SYM119".to_owned())]
    );
}

#[test]
fn the_list_leaves_out_an_entry_that_cant_be_opened() {
    let mut setup = closed_with("picker-listed-invalid", &[], &[]);
    setup.ask("bad", &[CATALOG_ID]);
    setup.settle();
    assert!(setup.picker.view().rows.first().unwrap().invalid);
    assert!(setup.listed().is_empty());
    assert!(setup.picker.picked(CATALOG_ID, "SYM000", None).is_none());
}

#[test]
fn a_listed_entry_opens_in_the_timeframe_asked_or_its_first() {
    let mut setup = closed_with("picker-picked", &[], &[]);
    setup.ask("sym007", &[CATALOG_ID]);
    setup.settle();
    let picked = setup.picker.picked(CATALOG_ID, "SYM007", None).unwrap();
    assert_eq!(picked.plugin, CATALOG_ID);
    assert_eq!(picked.entry.id, "SYM007");
    assert_eq!(picked.timeframe, Some(0), "its first");
    assert_eq!((picked.window, picked.chart), (WindowKey(0), ChartId(1)));
    let five = setup.picker.picked(CATALOG_ID, "SYM007", Some(1)).unwrap();
    assert_eq!(five.timeframe, Some(1));
    assert!(setup.picker.picked(CATALOG_ID, "SYM008", None).is_none());
    assert!(
        setup
            .picker
            .picked(SECOND_CATALOG_ID, "SYM007", None)
            .is_none()
    );
}

/// The index of `plugin`'s tab.
fn tab_of(setup: &Setup, plugin: &str) -> usize {
    setup
        .picker
        .tabs
        .iter()
        .position(|tab| tab.plugin == plugin)
        .unwrap()
}

#[test]
fn a_page_out_for_a_catalog_no_longer_asked_asks_for_nothing_more() {
    // `ask` with other catalogs, and `stop_asking` with none, each leave the catalog out.
    for stop in [false, true] {
        let mut setup = closed_with("picker-drop-in-flight", &[second_catalog_wasm()], &[]);
        setup.ask("sym", &[CATALOG_ID]);
        setup.step();
        let index = tab_of(&setup, CATALOG_ID);
        let now = Timestamp(setup.now);
        setup.picker.send(&mut setup.host, index, now);
        let tab = &mut setup.picker.tabs[index];
        assert!(tab.asking.is_some(), "the first page is out");
        // Near the end of the page that is coming, whose answer would ask for the next.
        tab.highlight = 45;
        if stop {
            setup.picker.stop_asking();
        } else {
            setup.ask("sym", &[SECOND_CATALOG_ID]);
        }
        setup.step();
        let tab = &setup.picker.tabs[index];
        assert!(tab.asking.is_none() && tab.wanted.is_none(), "stop {stop}");
        assert!(tab.rows.is_empty(), "stop {stop}: the late page is dropped");
        setup.step();
        let tab = &setup.picker.tabs[index];
        assert!(
            tab.asking.is_none() && tab.wanted.is_none(),
            "stop {stop}: nothing more goes out"
        );
    }
}

#[test]
fn asking_starts_a_catalog_that_isnt_running_and_keeps_one_that_is() {
    let mut setup = closed_with("picker-ask-running", &[broken_catalog_wasm()], &[]);
    setup.ask("sym00", &[CATALOG_ID]);
    setup.settle();
    let listed = setup.listed();
    assert_eq!(listed.len(), 10, "SYM000 to SYM009");

    // A running catalog, the only one, is asked again, not started again: its list stays until
    // the next page replaces it, where starting would empty it at once.
    setup.ask("sym01", &[CATALOG_ID]);
    let running = &setup.picker.tabs[tab_of(&setup, CATALOG_ID)];
    assert_eq!(running.rows.len(), 10, "the same instance, its list kept");
    assert_eq!(running.query, "sym00", "for the query before");
    assert_eq!(setup.host.open_catalogs().collect::<Vec<_>>(), [CATALOG_ID]);
    setup.settle();
    assert_eq!(setup.listed().first().unwrap().1, "SYM010", "it answers");

    // One that isn't running is started, though another is: this one doesn't start, so it
    // shows why and waits for nothing.
    setup.ask("sym", &[BROKEN_CATALOG_ID, CATALOG_ID]);
    let broken = &setup.picker.tabs[tab_of(&setup, BROKEN_CATALOG_ID)];
    assert!(broken.wanted.is_none(), "nothing to send");
    assert_eq!(
        broken.problem.as_ref().map(|problem| problem.shown.label),
        Some("Didn't start")
    );
    assert_eq!(setup.picker.loading(), [CATALOG_ID]);
}
