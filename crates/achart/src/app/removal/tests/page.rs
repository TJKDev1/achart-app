//! The page of a plugin in the manager, over what can happen while it's open.

use achart_draw::Rect;

use super::*;
use crate::test_support::{FEED_ID, feed_v2_wasm, feed_wasm};
use crate::trust::Trust;

const NARROW: LogicalSize<u32> = LogicalSize::new(420, 800);

/// Writes `module` into the folder of installed plugins with every permission it asks for, as
/// `achart --install` of another process does.
fn install(folder: &Path, module: Vec<u8>) {
    let path = folder.join("feed.wasm");
    fs::write(&path, module).unwrap();
    let mut other = Trust::new(crate::installed::folder_in(folder), bundled::table());
    let mut host = crate::test_support::host_with_sample(&folder.join("other"));
    other.start_install(&host, &path).unwrap();
    let Some(Shown::Install { prompt, .. }) = &mut other.shown else {
        panic!("it asks");
    };
    prompt.approve();
    other.settle(&mut host);
}

/// The app with the page of an installed feed open.
fn app_on_the_feeds_page(folder: &Path) -> (AChart, Host, WindowKey) {
    install(folder, feed_wasm());
    let (mut app, mut host, window) = full_app(folder);
    assert!(app.run_command(&mut host, window, PLUGINS));
    click_text(&mut app, &mut host, window, FEED_ID);
    assert_eq!(page(&app), Some(FEED_ID));
    (app, host, window)
}

/// The plugin whose page the manager shows, if the manager is open.
fn page(app: &AChart) -> Option<&str> {
    match &app.trust.shown {
        Some(Shown::Manager(manager)) => manager.shown_plugin(),
        _ => None,
    }
}

fn answer(app: &mut AChart, host: &mut Host, approves: bool) {
    let Some(Shown::Review { prompt, .. }) = &mut app.trust.shown else {
        panic!("the review is open");
    };
    if approves {
        prompt.approve();
    } else {
        prompt.refuse();
    }
    app.trust.settle(host);
}

#[test]
fn a_review_from_a_plugins_page_returns_to_it() {
    for approves in [true, false] {
        let folder = empty_folder(&format!("page-review-{approves}"));
        let (mut app, mut host, window) = app_on_the_feeds_page(&folder);
        click_text(&mut app, &mut host, window, "Review…");
        assert_eq!(page(&app), None, "the prompt covers it");
        answer(&mut app, &mut host, approves);
        assert_eq!(page(&app), Some(FEED_ID), "{approves}");
        assert!(draws(&mut app, &mut host, window, "Review…"));
    }
}

#[test]
fn a_plugin_updated_under_its_page_shows_its_new_version_after_a_review() {
    let folder = empty_folder("page-update");
    let (mut app, mut host, window) = app_on_the_feeds_page(&folder);
    let version = |app: &mut AChart, host: &mut Host| {
        let found = texts(app, host, window);
        let line = found.into_iter().map(|(text, _)| text);
        line.rev().find(|text| text.starts_with("Installed · "))
    };
    let first = version(&mut app, &mut host).unwrap();
    install(&folder, feed_v2_wasm());
    assert_eq!(
        version(&mut app, &mut host),
        Some(first),
        "as it was opened"
    );
    click_text(&mut app, &mut host, window, "Review…");
    answer(&mut app, &mut host, true);
    assert_eq!(page(&app), Some(FEED_ID));
    let second = version(&mut app, &mut host);
    assert_eq!(second.as_deref(), Some("Installed · 2.0.0"));

    // One that another process removed has no page to go back to.
    let installs = crate::installed::folder_in(&folder);
    installs.remove_anyway(FEED_ID).unwrap();
    click_text(&mut app, &mut host, window, "Review…");
    assert!(app.trust.is_open());
    assert_eq!(page(&app), None);
    assert!(!draws(&mut app, &mut host, window, FEED_ID));
}

#[test]
fn a_long_log_with_odd_characters_stays_in_its_box() {
    let folder = empty_folder("page-long-log");
    let (mut app, mut host, window) = app_with_a_log(&folder);
    let log = host.logs().written_by(SAMPLE_SOURCE);
    for line in 0..5_000 {
        log.write(LogLevel::Debug, &format!("Bar {line}"));
    }
    let wide = "wide ".repeat(4_000);
    let odd = [
        "",
        "\t tab\r\nand\n\nlines\n",
        "\u{1b}[31mred\u{1b}[0m \u{7} \0",
        "\u{202e}back to front\u{202c} \u{200b}\u{feff}",
        "שלום עולם 你好 👩‍👩‍👧‍👦 e\u{301}\u{301}\u{301}",
        &"x".repeat(20_000),
        &wide,
    ];
    for line in odd {
        log.write(LogLevel::Error, line);
    }
    log.write(LogLevel::Info, "The last");
    assert!(app.delivered(&mut host).unwrap());

    for size in [SIZE, NARROW] {
        let drawn = app.draw(&mut host, window, size).unwrap();
        let within = clip_of(&drawn, "The last", None);
        let within = within.unwrap_or_else(|| panic!("the newest line shows in {size:?}"));
        let width = f32::from(u16::try_from(size.width).unwrap());
        assert!(within.x >= 0.0 && within.x + within.width <= width);
        assert!(within.height > 0.0 && within.height < 800.0, "{within:?}");
    }

    let clipboard = Rc::new(RefCell::new(MemoryClipboard::default()));
    host.set_clipboard(Rc::<RefCell<MemoryClipboard>>::clone(&clipboard));
    click_text(&mut app, &mut host, window, "Copy");
    let copied = clipboard.borrow().text.clone().unwrap();
    assert!(copied.trim_end().ends_with("The last"));
    assert!(copied.contains("שלום עולם"));
    assert!(draws(&mut app, &mut host, window, "Copied"));
}

/// The innermost clip around `text`, if it's drawn: `within`, unless there is one further in.
fn clip_of(commands: &[Command], text: &str, within: Option<Rect>) -> Option<Rect> {
    commands.iter().find_map(|command| match command {
        Command::Text { content, .. } if content == text => within,
        Command::Clip { rect, commands, .. } => clip_of(commands, text, Some(*rect)),
        Command::Text { .. }
        | Command::FillRects { .. }
        | Command::FillTriangles { .. }
        | Command::Segments { .. }
        | Command::Polyline { .. }
        | Command::StrokeRects { .. }
        | Command::Shadow { .. } => None,
    })
}

#[test]
fn a_plugins_page_goes_with_the_keyboard_to_a_second_window() {
    let folder = empty_folder("page-windows");
    let (mut app, mut host, first) = app_with_a_log(&folder);
    let second = crate::app::tests::open_other(&mut app, &mut host);
    let shows = |app: &mut AChart, host: &mut Host| {
        [first, second].map(|window| draws(app, host, window, "Lost a bar"))
    };
    app.focused(&mut host, first, true);
    assert_eq!(shows(&mut app, &mut host), [true, false]);
    app.focused(&mut host, first, false);
    app.focused(&mut host, second, true);
    assert_eq!(shows(&mut app, &mut host), [false, true]);

    host.logs()
        .written_by(SAMPLE_SOURCE)
        .write(LogLevel::Warn, "Lost another");
    assert!(app.delivered(&mut host).unwrap());
    assert!(draws(&mut app, &mut host, second, "Lost another"));
    // The other window's own things stay its own.
    let at = Point::new(600.0, 400.0);
    click(&mut app, &mut host, first, at);
    assert_eq!(page(&app), Some(SAMPLE_SOURCE), "a press there leaves it");
    press(
        &mut app,
        &mut host,
        second,
        &named_key_press(NamedKey::Escape),
    );
    assert!(app.trust.is_open(), "the first goes back to the list");
    assert_eq!(page(&app), None);
}
