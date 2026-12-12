use std::fs;
use std::path::Path;

use achart_core::Timestamp;
use achart_desktop::{ChartView, Host, MultiWindowApp, WORKSPACE_FILE, Windows};
use achart_draw::theme::{Palette, Theme};

use super::{AChart, AUTOSAVE_EVERY, Closing, Failures, Saver, first_layout};
use crate::test_support::{empty_folder, host_with_sample};
use crate::workspace;

/// The app on a new workspace in `folder`, as `main` starts it, with its host.
fn app(folder: &Path) -> (AChart, Host) {
    let mut host = host_with_sample(folder);
    let preferences = achart_desktop::Preferences::empty(folder.join("preferences.toml"));
    let started = workspace::open(&mut host, &preferences, folder).unwrap();
    let mut windows = Windows::new(host.bus());
    windows.open(ChartView::new(Vec::new()), started.chart);
    let app = AChart {
        source: started.source,
        windows,
        theme: Theme::new(Palette::Dark),
        saver: Saver::unsaved(folder.to_path_buf()),
        closing: Closing::No,
        failures: Failures::default(),
    };
    (app, host)
}

fn minutes(count: i64) -> Timestamp {
    Timestamp(count * 60_000_000_000)
}

#[test]
fn autosave_waits_for_its_interval_and_a_change() {
    let folder = empty_folder("autosave");
    let (app, mut host) = app(&folder);
    let layout = first_layout(&app.windows);
    let mut saver = Saver::unsaved(folder.clone());
    let mut autosave = |host: &mut Host, now| saver.autosave(host, layout.as_ref(), now).unwrap();
    assert!(
        !autosave(&mut host, minutes(0)),
        "the first call starts the clock"
    );
    assert!(!autosave(&mut host, minutes(4)), "not due yet");
    assert!(autosave(&mut host, minutes(5)), "due, and never saved");
    assert!(
        folder.join(WORKSPACE_FILE).is_file(),
        "the workspace was written"
    );
    assert!(
        !autosave(&mut host, minutes(10)),
        "due, but nothing changed"
    );
    workspace::add_sample(&mut host, &achart_desktop::Preferences::empty("unused")).unwrap();
    assert!(!autosave(&mut host, minutes(12)), "changed, but not due");
    assert!(autosave(&mut host, minutes(15)), "due, and changed");
    assert_eq!(AUTOSAVE_EVERY, minutes(5).0, "five minutes apart");
}

#[test]
fn a_saver_for_an_opened_workspace_waits_for_a_change() {
    let folder = empty_folder("opened");
    let (app, mut host) = app(&folder);
    let layout = first_layout(&app.windows);
    let mut saver = Saver::new(folder.clone(), &host, layout.as_ref());
    saver
        .autosave(&mut host, layout.as_ref(), minutes(0))
        .unwrap();
    let wrote = saver
        .autosave(&mut host, layout.as_ref(), minutes(5))
        .unwrap();
    assert!(!wrote, "the graph is as it was opened");
    assert!(!folder.join(WORKSPACE_FILE).exists(), "nothing written");
}

#[test]
fn closing_saves_at_the_next_step_then_closes() {
    let folder = empty_folder("close");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    app.close_requested(window);
    assert_eq!(app.windows().len(), 1, "open until the step saves");
    app.before_step(&mut host, minutes(1)).unwrap();
    assert!(folder.join(WORKSPACE_FILE).is_file(), "saved");
    assert!(app.windows().is_empty(), "then closed");
}

#[test]
fn a_failed_save_at_close_keeps_the_window_until_a_second_close() {
    let folder = empty_folder("close-fails");
    let (mut app, mut host) = app(&folder);
    // A file where the workspace's folder should be, so the save can't write into it.
    let blocked = folder.join("blocked");
    fs::write(&blocked, b"").unwrap();
    app.saver = Saver::unsaved(blocked);
    let window = app.windows.keys()[0];
    app.close_requested(window);
    app.before_step(&mut host, minutes(1)).unwrap();
    assert_eq!(app.closing, Closing::SaveFailed, "the save failed");
    assert_eq!(app.windows().len(), 1, "the window stays open");
    app.close_requested(window);
    assert!(app.windows().is_empty(), "a second close quits");
}

#[test]
fn a_repeated_failure_is_reported_once() {
    let mut failures = Failures::default();
    let mut step = |outcome: Option<&str>| {
        failures.stepping();
        if let Some(message) = outcome {
            return failures.failed(message.into());
        }
        failures.delivered();
        None
    };
    assert_eq!(step(Some("a")), Some("a".into()), "the first failure");
    assert_eq!(step(Some("a")), None, "the same again");
    assert_eq!(step(Some("b")), Some("b".into()), "a different one");
    assert_eq!(step(None), None, "a step that succeeds");
    assert_eq!(step(Some("b")), Some("b".into()), "after a success");
}

#[test]
fn delivering_after_input_doesnt_count_as_a_successful_step() {
    let mut failures = Failures::default();
    failures.stepping();
    assert!(failures.failed("a".into()).is_some(), "reported");
    // The bus delivers after the failed step, and after input, with no step between.
    failures.delivered();
    failures.delivered();
    failures.stepping();
    assert_eq!(failures.failed("a".into()), None, "no step succeeded");
}
