//! Tests of Trade mode: the switch, the order ticket's place in the dock, and what is saved of them.

use std::collections::BTreeSet;

use achart_sdk::Shell as _;
use achart_sdk::core::{ChartId, WindowId};
use achart_sdk::draw::input::PointerAction;
use achart_sdk::draw::theme::{LengthToken, Lengths};
use achart_sdk::draw::{Command, Point, Rect};
use achart_sdk::host::command::Availability;
use achart_sdk::shell::{
    Installed, Item, KeyboardTarget, PanelPlugin, ShellViewed, WindowPanel, WindowView,
};
use achart_ui::{ButtonKind, Widget};

use super::chrome_parts::buttons;
use super::details::text_origins;
use super::top_bar::{flat, items, menu, roomy};
use super::{
    FixedMeasure, Recorded, Recorder, click, near, pointer_event, run_cmd, sample_chart,
    sample_view, send,
};
use crate::Workstation;
use crate::chrome::{Compact, Message, TopBar, app_controls};
use crate::layout::{DockGeometry, Docked, Geometry, Metrics, TicketGeometry, Wanted};
use crate::state::{LayoutState, StateError, TradeLayout};
use crate::trade::{KEY_TICKET, MODE_COMMAND, TICKET, TICKET_COMMAND, Ticket, TradeBar};

const WINDOW: WindowId = WindowId(0);
/// The nodes of the panels in [`view`].
const LIST: u64 = 11;
const ORDER: u64 = 12;

/// The text size the design's sizes are for.
fn lengths() -> Lengths {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::TextMd, 13.0);
    // Not 2, so that twice as much isn't 2 more.
    lengths.set_length(LengthToken::FocusWidth, 3.0);
    lengths
}

/// The watchlist's plugin, and the ticket's too if `has_ticket`.
fn installed(has_ticket: bool) -> Installed {
    let plugin = |id: &str, name: &str| PanelPlugin {
        plugin: id.into(),
        name: name.into(),
    };
    let ticket = has_ticket.then(|| plugin(TICKET, "Order"));
    let list = plugin("panel.watchlist", "Watchlist");
    Installed {
        panels: [list].into_iter().chain(ticket).collect(),
        ..Installed::default()
    }
}

/// A window of 1,200 by 800 pixels with one chart and the panels `nodes`.
fn view(nodes: &[u64]) -> WindowView {
    let panels = nodes.iter().map(|&node| WindowPanel {
        node,
        plugin: if node == ORDER {
            TICKET.into()
        } else {
            "panel.watchlist".into()
        },
        title: if node == ORDER { "Order" } else { "Watchlist" }.into(),
    });
    let chart = sample_chart(1, "BTCUSDT", "1h", None);
    sample_view(
        0,
        vec![chart],
        panels.collect(),
        KeyboardTarget::Chart(ChartId(1)),
    )
}

/// `view` in a window `width` by `height`.
fn sized(width: f32, height: f32) -> WindowView {
    let mut view = view(&[LIST, ORDER]);
    (view.width, view.height) = (width, height);
    (view.content.width, view.content.height) = (width, height);
    view
}

fn show(shell: &mut Workstation<Recorder>, view: &WindowView) -> ShellViewed {
    shell.view(view, &lengths(), &FixedMeasure).unwrap()
}

/// A shell with the ticket's plugin that starts with `state` and has drawn `view`.
fn started(state: LayoutState, view: &WindowView) -> Workstation<Recorder> {
    let mut shell = Workstation::with_actions(state, Recorder::default());
    shell.installed(installed(true)).unwrap();
    show(&mut shell, view);
    shell
}

/// A state whose window is in Trade mode.
fn trading() -> LayoutState {
    let mut state = LayoutState::default();
    let layout = TradeLayout {
        on: true,
        ticket_closed: false,
    };
    state.trade.insert(WINDOW, layout);
    state
}

/// The panels `viewed` places, with their areas.
fn placed(viewed: &ShellViewed) -> Vec<(u64, Rect)> {
    let panel = |item: &Item| match item {
        Item::Panel { node, area, .. } => Some((*node, *area)),
        Item::Drawing { .. } | Item::Charts { .. } => None,
    };
    viewed.items.iter().filter_map(panel).collect()
}

/// The nodes of the panels on show once `shell` draws `view`.
fn on_show(shell: &mut Workstation<Recorder>, view: &WindowView) -> Vec<u64> {
    placed(&show(shell, view))
        .into_iter()
        .map(|(node, _)| node)
        .collect()
}

fn dock(shell: &Workstation<Recorder>) -> DockGeometry {
    shell.windows[&WINDOW].geometry.dock.expect("a dock")
}

fn ticket(shell: &Workstation<Recorder>) -> TicketGeometry {
    dock(shell).ticket.expect("a ticket in the dock")
}

fn middle(rect: Rect) -> Point {
    Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

/// The texts the shell itself draws in the dock.
fn dock_texts(viewed: &ShellViewed) -> Vec<String> {
    let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
        panic!("the strips");
    };
    let texts = text_origins(commands).into_iter();
    let in_dock = texts.filter(|(_, at)| at.x > 900.0 && at.y > 40.0);
    in_dock.map(|(text, _)| text.to_owned()).collect()
}

/// Every polyline in `commands`, in order.
fn polylines(commands: &[Command], out: &mut Vec<Vec<Point>>) {
    for command in commands {
        if let Command::Polyline { points, .. } = command {
            out.push(points.clone());
        } else if let Command::Clip { commands, .. } = command {
            polylines(commands, out);
        }
    }
}

/// The app's controls at the right of the bar with `trade`, less what `compact` leaves out.
fn controls(trade: Option<TradeBar>, compact: Compact) -> Widget<'static, Message> {
    let view = view(&[]);
    let shell = started(LayoutState::default(), &view);
    let installed = Installed::default();
    let bar = TopBar {
        installed: &installed,
        other_windows: &[],
        other_charts: false,
        has_tools: false,
        trade,
        fit: roomy(),
    };
    app_controls(&view, &shell.state, &bar, compact)
}

/// What the Layout menu of `bar` lists.
fn layout_items(bar: &Widget<'static, Message>) -> Vec<String> {
    items(menu(bar, "Layout"))
}

#[test]
fn without_a_ticket_plugin_the_shell_draws_and_saves_what_it_did_before_trade_mode() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(installed(false)).unwrap();
    let view = view(&[LIST]);
    let before = show(&mut shell, &view);
    assert_eq!(placed(&before).len(), 1);
    assert!(near(dock(&shell).frame.width, 232.0));
    let bar = shell.top_tree(&view, None, roomy());
    let trade = shell.trade_bar(WINDOW, &shell.windows[&WINDOW].geometry);
    assert_eq!(trade, None);
    assert_eq!(
        flat(&bar),
        [
            "BTCUSDT",
            "|",
            "seg 15m 1h 4h 1D@1",
            "menu More",
            "Fill",
            "Search",
            "menu Layout"
        ],
        "no switch"
    );
    let today = [
        "Split right",
        "Split below",
        "(Close chart)",
        "-",
        "New window",
        "-",
        "Watchlist",
        "-",
        "Hide panels",
    ];
    assert_eq!(layout_items(&bar), today);

    for command in [MODE_COMMAND, TICKET_COMMAND] {
        let hidden = (command.to_owned(), Availability::Hidden);
        assert!(shell.actions.availability.contains(&hidden), "{command}");
        assert!(run_cmd(&mut shell, command).is_err(), "{command}");
    }
    assert_eq!(show(&mut shell, &view), before, "nor do the commands act");
    assert_eq!(shell.actions.calls, []);
    // The header with version 1, the rail and the panels shown, and two empty tables.
    assert_eq!(shell.save().unwrap(), *b"ACSD\x01\x03\0\0\0\0\0\0\0\0");
}

#[test]
fn trade_opens_a_ticket_once_and_ta_only_hides_it() {
    let mut shell = started(LayoutState::default(), &view(&[LIST]));
    shell.apply_message(WINDOW, Message::SetTrade(true));
    let opened = Recorded::OpenPanel(WINDOW, TICKET.into());
    assert_eq!(shell.actions.calls, std::slice::from_ref(&opened));
    let both = view(&[LIST, ORDER]);
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);

    let bar = shell.windows[&WINDOW].geometry.top_bar;
    shell.apply_message(WINDOW, Message::SetTrade(false));
    assert_eq!(on_show(&mut shell, &both), [LIST], "TA has the list alone");
    let now = shell.windows[&WINDOW].geometry.top_bar;
    assert_eq!(now, bar, "the bar's controls stay where they are");
    assert!(near(dock(&shell).frame.width, 232.0));
    shell.apply_message(WINDOW, Message::SetTrade(true));
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);
    assert_eq!(shell.actions.calls, [opened], "neither closed nor opened");
}

#[test]
fn undoing_the_ticket_goes_back_to_ta_and_a_redo_to_trade() {
    let both = view(&[LIST, ORDER]);
    let mut shell = started(trading(), &both);
    assert!(shell.is_trading(WINDOW));
    assert_eq!(on_show(&mut shell, &view(&[LIST])), [LIST]);
    assert!(!shell.is_trading(WINDOW), "undone");
    assert_eq!(shell.state.trade[&WINDOW], TradeLayout::default());
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER], "redone");
    assert!(shell.is_trading(WINDOW));
}

#[test]
fn removing_the_tickets_plugin_changes_neither_the_dock_nor_what_is_saved() {
    for (state, nodes) in [
        (trading(), [LIST, ORDER]),
        (LayoutState::default(), [LIST, ORDER]),
        // The ticket was open before the watchlist, so it is the window's first panel.
        (trading(), [ORDER, LIST]),
    ] {
        let both = view(&nodes);
        let mut shell = started(state.clone(), &both);
        let shown = on_show(&mut shell, &both);
        let saved = shell.save().unwrap();
        shell.installed(installed(false)).unwrap();
        let title = dock_texts(&show(&mut shell, &both));
        assert!(
            title.contains(&"Watchlist".to_owned()),
            "no tabs: {title:?}"
        );
        // Its panel may stay in the window without its plugin, or go with it.
        for left in [&both, &view(&[LIST])] {
            assert_eq!(on_show(&mut shell, left), [LIST], "{nodes:?}");
            assert!(!shell.is_trading(WINDOW));
            assert_eq!(shell.save().unwrap(), saved);
        }
        shell.installed(installed(true)).unwrap();
        assert_eq!(on_show(&mut shell, &both), shown, "as it was, with it back");
    }

    let mut hidden = started(trading(), &view(&[LIST, ORDER]));
    hidden.apply_message(WINDOW, Message::TogglePanels);
    hidden.installed(installed(false)).unwrap();
    assert_eq!(on_show(&mut hidden, &view(&[LIST, ORDER])), []);

    let mut late = Workstation::with_actions(LayoutState::default(), Recorder::default());
    show(&mut late, &view(&[LIST, ORDER]));
    late.installed(installed(true)).unwrap();
    assert_eq!(on_show(&mut late, &view(&[LIST, ORDER])), [LIST], "TA");
}

#[test]
fn the_cross_forgets_the_pointer_that_pressed_it() {
    let both = view(&[LIST, ORDER]);
    let cross = |viewed: ShellViewed| viewed.items.last().cloned();
    let mut shell = started(trading(), &both);
    let still = cross(show(&mut shell, &both));
    let at = middle(ticket(&shell).close.rect);
    click(&mut shell, at, &lengths());
    assert_eq!(on_show(&mut shell, &both), [LIST]);
    let away = pointer_event(PointerAction::Moved, Point::new(300.0, 300.0));
    send(&mut shell, away, &lengths());
    shell.apply_message(WINDOW, Message::ToggleTicket);
    assert_eq!(cross(show(&mut shell, &both)), still, "without its hover");
}

#[test]
fn a_second_command_before_the_next_view_opens_no_second_ticket() {
    let mut shell = started(LayoutState::default(), &view(&[LIST]));
    let opened = Recorded::OpenPanel(WINDOW, TICKET.into());
    run_cmd(&mut shell, MODE_COMMAND).unwrap();
    assert!(shell.is_trading(WINDOW));
    run_cmd(&mut shell, MODE_COMMAND).unwrap();
    assert!(!shell.is_trading(WINDOW), "back in TA");
    assert_eq!(shell.actions.calls, std::slice::from_ref(&opened));

    let mut shell = started(LayoutState::default(), &view(&[LIST]));
    for command in [MODE_COMMAND, TICKET_COMMAND, TICKET_COMMAND] {
        run_cmd(&mut shell, command).unwrap();
    }
    // The recorder's first node is 1. Closed, then shown again, which takes the keyboard there.
    let keyboard = Recorded::KeyboardTarget(WINDOW, KeyboardTarget::Panel(1));
    assert_eq!(shell.actions.calls, [opened, keyboard]);
    assert!(!shell.state.trade[&WINDOW].ticket_closed);
}

#[test]
fn trade_in_a_window_without_room_changes_only_the_mode() {
    let small = |nodes: &[u64]| WindowView {
        panels: view(nodes).panels,
        ..sized(863.0, 800.0)
    };
    let mut shell = started(LayoutState::default(), &small(&[LIST]));
    shell.apply_message(WINDOW, Message::TogglePanels);
    shell.apply_message(WINDOW, Message::SetTrade(true));
    assert_eq!(shell.actions.calls, [], "nothing opens");
    assert_eq!(
        on_show(&mut shell, &small(&[LIST])),
        [],
        "the dock stays hidden"
    );
    let bar =
        |shell: &Workstation<Recorder>| shell.trade_bar(WINDOW, &shell.windows[&WINDOW].geometry);
    assert_eq!(bar(&shell), Some(TradeBar::On(Ticket::NoRoom)));

    // With room it opens once the user asks for it, in each of these ways.
    let roomy = view(&[LIST]);
    for ask in [
        |shell: &mut Workstation<Recorder>| {
            shell.apply_message(WINDOW, Message::ToggleTicket);
        },
        |shell: &mut Workstation<Recorder>| {
            shell.apply_message(WINDOW, Message::SetTrade(true));
        },
        |shell: &mut Workstation<Recorder>| run_cmd(shell, TICKET_COMMAND).unwrap(),
    ] {
        let mut shell = started(trading(), &roomy);
        assert_eq!(on_show(&mut shell, &roomy), [LIST]);
        assert_eq!(bar(&shell), Some(TradeBar::On(Ticket::Closed)));
        assert_eq!(shell.actions.calls, []);
        ask(&mut shell);
        let opened = Recorded::OpenPanel(WINDOW, TICKET.into());
        assert_eq!(shell.actions.calls.first(), Some(&opened));
    }
}

#[test]
fn a_closed_window_is_saved_no_more_and_comes_back_as_it_was() {
    let both = view(&[LIST, ORDER]);
    let other = WindowView {
        window: WindowId(1),
        ..view(&[LIST])
    };
    let mut shell = started(trading(), &both);
    show(&mut shell, &other);
    assert_eq!(shell.save().unwrap()[4], 2);
    run_cmd(&mut shell, "forget-window").unwrap();
    assert_eq!(shell.save().unwrap()[4], 1, "every open window is in TA");
    assert_eq!(
        shell.other_windows(WindowId(1)),
        [],
        "nor can a chart go there"
    );
    // An undo opens it again.
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);
    assert_eq!(shell.save().unwrap()[4], 2);
}

#[test]
fn the_ticket_has_its_height_below_the_list_in_a_wider_dock() {
    // 13 px text: 288 wide, and 457 high, or 443 in a window at most 808 high.
    for (height, ticket_h) in [(809.0, 457.0), (808.0, 443.0)] {
        let mut shell = started(trading(), &sized(1200.0, height));
        let dock = dock(&shell);
        assert!(near(dock.frame.width, 288.0));
        let areas = placed(&show(&mut shell, &sized(1200.0, height)));
        let [(LIST, list), (ORDER, order)] = areas.as_slice() else {
            panic!("the list, then the ticket: {areas:?}");
        };
        let foot = dock.frame.y + dock.frame.height;
        // The divider above it is part of its height.
        assert!(near(order.y, foot - ticket_h + 1.0), "{order:?}");
        assert!(near(order.y + order.height, foot));
        assert!(near(list.y + list.height, foot - ticket_h));
        assert!(near(list.width, order.width) && near(list.x, order.x));
    }
}

#[test]
fn a_ticket_alone_fills_the_dock_and_only_one_below_a_list_has_a_divider() {
    let lines = |nodes: &[u64]| {
        let mut shell = started(trading(), &view(nodes));
        let viewed = show(&mut shell, &view(nodes));
        let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
            panic!("the strips");
        };
        let segments = commands.iter().filter_map(|command| {
            if let Command::Segments { segments, .. } = command {
                Some(segments.clone())
            } else {
                None
            }
        });
        let area = ticket(&shell).area;
        let above = [
            Point::new(area.x, area.y - 0.5),
            Point::new(area.x + area.width, area.y - 0.5),
        ];
        let frame = dock(&shell).frame;
        let left = [
            Point::new(frame.x + 0.5, frame.y),
            Point::new(frame.x + 0.5, frame.y + frame.height),
        ];
        let drawn: Vec<[Point; 2]> = segments.flatten().collect();
        (drawn.contains(&left), drawn.contains(&above))
    };
    assert_eq!(lines(&[LIST, ORDER]), (true, true));
    assert_eq!(lines(&[ORDER]), (true, false));

    let mut shell = started(trading(), &view(&[ORDER]));
    let frame = dock(&shell).frame;
    let area = ticket(&shell).area;
    assert!(near(area.y, frame.y) && near(area.height, frame.height));
    assert_eq!(placed(&show(&mut shell, &view(&[ORDER]))), [(ORDER, area)]);
    let title = Point::new(area.x + 20.0, area.y + 15.0);
    assert_eq!(shell.zone_at(WINDOW, title), None, "the ticket's own");
}

#[test]
fn the_cross_at_the_end_of_the_tickets_heading_closes_it() {
    let both = view(&[LIST, ORDER]);
    let mut shell = started(trading(), &both);
    let viewed = show(&mut shell, &both);
    let place = ticket(&shell);
    let cross = place.close.rect;
    // A control, 4 in from the corner of the ticket's area.
    let control = shell.windows[&WINDOW].metrics.control;
    let corner = place.area.x + place.area.width - 4.0;
    assert!(near(cross.x + cross.width, corner) && near(cross.width, control));
    assert!(near(cross.y, place.area.y + 4.0) && near(cross.height, control));
    let Some(Item::Drawing {
        commands, regions, ..
    }) = viewed.items.last()
    else {
        panic!("the cross is above the ticket: {:?}", viewed.items);
    };
    assert_eq!(regions, &[cross], "it takes only its own place");
    assert!(!commands.is_empty());
    let mut lines = Vec::new();
    polylines(commands, &mut lines);
    let points = lines.concat();
    let edge =
        |of: fn(&Point) -> f32, pick: fn(f32, f32) -> f32| points.iter().map(of).reduce(pick);
    let centre = |of: fn(&Point) -> f32| {
        let ends = edge(of, f32::min).zip(edge(of, f32::max));
        ends.map(|(low, high)| f32::midpoint(low, high))
            .expect("lines")
    };
    let Some(Command::Clip { offset, rect, .. }) = commands.last() else {
        panic!("the button in its strip: {commands:?}");
    };
    let glyph = Point::new(
        offset.x + centre(|point| point.x),
        offset.y + centre(|point| point.y),
    );
    // A focus ring's reach on each side of the control.
    let reach = control + 2.0 * shell.windows[&WINDOW].metrics.ring;
    assert!(
        near(rect.width, reach) && near(rect.height, reach),
        "{rect:?}"
    );
    let within = |a: f32, b: f32| (a - b).abs() <= 1.0;
    assert!(
        within(glyph.x, middle(cross).x) && within(glyph.y, middle(cross).y),
        "drawn where it is pressed: {glyph:?} in {cross:?}"
    );

    let lengths = lengths();
    let moved = PointerAction::Moved;
    assert!(send(&mut shell, pointer_event(moved, middle(cross)), &lengths).redraw);
    let away = Point::new(300.0, 300.0);
    let left = send(&mut shell, pointer_event(moved, away), &lengths);
    assert!(left.redraw, "it doesn't stay lit");
    click(&mut shell, middle(cross), &lengths);
    assert_eq!(on_show(&mut shell, &both), [LIST]);
    assert!(shell.is_trading(WINDOW), "still in Trade");
    assert_eq!(shell.actions.calls, [], "the panel stays open");
    assert!(near(dock(&shell).frame.width, 232.0));
}

#[test]
fn a_closed_ticket_stays_closed_through_ta_until_it_is_shown_again() {
    let both = view(&[LIST, ORDER]);
    let mut shell = started(trading(), &both);
    shell.apply_message(WINDOW, Message::ToggleTicket);
    for on in [false, true] {
        shell.apply_message(WINDOW, Message::SetTrade(on));
        assert_eq!(on_show(&mut shell, &both), [LIST], "Trade {on}");
    }
    shell.apply_message(WINDOW, Message::ToggleTicket);
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);

    // With the dock hidden the ticket is too, and showing it or choosing Trade brings the dock back.
    for message in [Message::ToggleTicket, Message::SetTrade(true)] {
        shell.apply_message(WINDOW, Message::TogglePanels);
        assert_eq!(on_show(&mut shell, &both), []);
        shell.apply_message(WINDOW, message);
        assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);
    }
    assert_eq!(shell.actions.calls, []);
}

#[test]
fn the_ticket_gives_way_before_the_dock_in_a_small_window() {
    // The dock is a third of the window at most, so 288 needs 864. In height the top bar takes 40, the
    // status bar 20, the ticket 443, the list's heading 32 and four controls 112.
    let fits = [
        ((864.0, 800.0), vec![LIST, ORDER]),
        ((863.0, 800.0), vec![LIST]),
        ((1200.0, 647.0), vec![LIST, ORDER]),
        ((1200.0, 646.0), vec![LIST]),
        ((480.0, 800.0), vec![]),
    ];
    for ((width, height), panels) in fits {
        let view = sized(width, height);
        let mut shell = started(trading(), &view);
        assert_eq!(on_show(&mut shell, &view), panels, "{width} by {height}");
        let geometry = &shell.windows[&WINDOW].geometry;
        let has_ticket = panels.contains(&ORDER);
        assert_eq!(geometry.fits_ticket, has_ticket);
        assert!(geometry.charts.width >= shell.windows[&WINDOW].metrics.min_chart_w);
        let shown = if has_ticket {
            Ticket::Shown
        } else {
            Ticket::NoRoom
        };
        assert_eq!(shell.trade_bar(WINDOW, geometry), Some(TradeBar::On(shown)));

        // What is open doesn't change what fits.
        shell.apply_message(WINDOW, Message::SetTrade(false));
        show(&mut shell, &view);
        assert_eq!(shell.windows[&WINDOW].geometry.fits_ticket, has_ticket);
    }
}

#[test]
fn a_dock_needs_more_height_than_its_heading() {
    let metrics = Metrics::of(&lengths(), &FixedMeasure, &[]);
    let wanted = Wanted {
        rail: false,
        dock: Some(Docked::Panels),
        status: false,
    };
    let least = metrics.top_bar_h + metrics.dock_header_h;
    for (height, fits) in [(least, false), (least + 1.0, true)] {
        let geometry = Geometry::compute(sized(1200.0, height).content, &metrics, wanted);
        assert_eq!((geometry.fits_dock, geometry.dock.is_some()), (fits, fits));
    }
}

#[test]
fn a_ticket_without_room_is_left_alone() {
    let small = sized(863.0, 800.0);
    let mut shell = started(trading(), &small);
    shell.apply_message(WINDOW, Message::ToggleTicket);
    run_cmd(&mut shell, TICKET_COMMAND).unwrap();
    assert!(run_cmd(&mut shell, "show-panel.panel.ticket").is_err());
    shell.apply_message(WINDOW, Message::OpenPanel(TICKET.into()));
    assert_eq!(shell.actions.calls, []);
    assert!(!shell.state.trade[&WINDOW].ticket_closed);
    assert_eq!(
        on_show(&mut shell, &view(&[LIST, ORDER])),
        [LIST, ORDER],
        "it comes back with the room"
    );
}

#[test]
fn the_commands_switch_the_mode_and_give_an_opened_ticket_the_keyboard() {
    let both = view(&[LIST, ORDER]);
    let mut shell = started(LayoutState::default(), &both);
    run_cmd(&mut shell, TICKET_COMMAND).unwrap();
    assert_eq!(on_show(&mut shell, &both), [LIST], "TA has no ticket");
    run_cmd(&mut shell, MODE_COMMAND).unwrap();
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);
    assert_eq!(shell.actions.calls, [], "the chart keeps the keyboard");
    run_cmd(&mut shell, TICKET_COMMAND).unwrap();
    assert_eq!(on_show(&mut shell, &both), [LIST]);
    assert_eq!(shell.actions.calls, []);
    run_cmd(&mut shell, TICKET_COMMAND).unwrap();
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);
    let target = Recorded::KeyboardTarget(WINDOW, KeyboardTarget::Panel(ORDER));
    assert_eq!(shell.actions.calls, [target]);
    run_cmd(&mut shell, MODE_COMMAND).unwrap();
    assert_eq!(on_show(&mut shell, &both), [LIST]);
}

#[test]
fn opening_the_ticket_as_a_panel_goes_to_trade() {
    let both = view(&[LIST, ORDER]);
    let mut shell = started(LayoutState::default(), &both);
    shell.apply_message(WINDOW, Message::OpenPanel(TICKET.into()));
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);
    shell.apply_message(WINDOW, Message::SetTrade(false));
    run_cmd(&mut shell, "show-panel.panel.ticket").unwrap();
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER]);
    assert_eq!(shell.actions.calls, [], "the one that is open");

    let list = view(&[LIST]);
    let mut shell = started(LayoutState::default(), &list);
    shell.apply_message(WINDOW, Message::OpenPanel("panel.watchlist".into()));
    assert!(!shell.is_trading(WINDOW), "any other panel doesn't");
    run_cmd(&mut shell, "show-panel.panel.ticket").unwrap();
    assert_eq!(shell.actions.calls, [], "it may be about to open");
    assert_eq!(on_show(&mut shell, &both), [LIST, ORDER], "and shows then");
}

#[test]
fn the_bar_has_the_switch_and_in_trade_the_tickets_button() {
    let flat_bar = |trade, compact| flat(&controls(trade, compact)).join(", ");
    let on = Some(TradeBar::On(Ticket::Shown));
    let rest = "|, Search, menu Layout";
    let bar = flat_bar(Some(TradeBar::Off), Compact::Full);
    assert_eq!(bar, format!("seg TA Trade@0, {rest}"));
    let bar = flat_bar(on, Compact::SearchIcon);
    assert_eq!(bar, format!("Order ticket, |, seg TA Trade@1, {rest}"));
    let bar = flat_bar(on, Compact::NoTicket);
    assert_eq!(bar, format!("seg TA Trade@1, {rest}"));
    assert_eq!(flat_bar(on, Compact::NoTrade), "Search, menu Layout");

    let last = |trade| layout_items(&controls(trade, Compact::NoTrade)).split_off(6);
    assert_eq!(last(Some(TradeBar::Off)), ["Trade mode"]);
    assert_eq!(last(on), ["TA mode", "Hide ticket"]);
    assert_eq!(last(Some(TradeBar::On(Ticket::Closed))), ["TA mode"]);
    assert_eq!(layout_items(&controls(None, Compact::Full)).len(), 5);
}

#[test]
fn the_switch_chooses_the_mode_it_names() {
    let bar = controls(Some(TradeBar::Off), Compact::Full);
    let Widget::Stack(stack) = &bar else {
        panic!("a row");
    };
    let switch = stack.children.iter().find_map(|child| {
        if let Widget::Segmented(choices) = child {
            choices.on_select.as_ref()
        } else {
            None
        }
    });
    let switch = switch.expect("the switch");
    assert_eq!(switch.message(0), Message::SetTrade(false));
    assert_eq!(switch.message(1), Message::SetTrade(true));
}

#[test]
fn the_tickets_button_is_on_while_it_shows_and_greyed_without_room() {
    for (ticket, kind, message) in [
        (Ticket::Shown, ButtonKind::On, Some(Message::ToggleTicket)),
        (Ticket::Closed, ButtonKind::Off, Some(Message::ToggleTicket)),
        (Ticket::NoRoom, ButtonKind::Off, None),
    ] {
        let bar = controls(Some(TradeBar::On(ticket)), Compact::Full);
        let buttons = buttons(&bar);
        let button = buttons.iter().find(|button| button.key == KEY_TICKET);
        let button = button.expect("the ticket's button");
        assert_eq!((button.kind, &button.on_press), (kind, &message));
    }
}

#[test]
fn the_tickets_icon_is_a_panel_at_the_right() {
    let both = view(&[LIST, ORDER]);
    let mut shell = started(trading(), &both);
    let viewed = show(&mut shell, &both);
    let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
        panic!("the strips");
    };
    let mut lines = Vec::new();
    polylines(commands, &mut lines);
    let frame = lines
        .iter()
        .position(|line| line.len() == 5)
        .expect("its frame");
    let [top, _, bottom, ..] = lines[frame].as_slice() else {
        panic!("a rectangle");
    };
    let [from, to] = lines[frame + 1].as_slice() else {
        panic!("a line");
    };
    assert!(near(from.x, to.x), "upright");
    assert!(near(from.x, top.x + (bottom.x - top.x) * 2.0 / 3.0));
    assert!(near(from.y, top.y) && near(to.y, bottom.y), "top to bottom");
}

#[test]
fn a_windows_mode_and_closed_ticket_are_saved_for_each_window() {
    let layouts = [(true, false), (true, true), (false, true)];
    let mut state = LayoutState::default();
    for (window, (on, ticket_closed)) in (0..).zip(layouts) {
        let layout = TradeLayout { on, ticket_closed };
        state.trade.insert(WindowId(window), layout);
    }
    state.active_panel.insert(WindowId(1), LIST);
    let saved = state.encode(None);
    assert_eq!(LayoutState::decode(&saved), Ok(state.clone()));

    let live = BTreeSet::from([WindowId(1)]);
    let kept = LayoutState::decode(&state.encode(Some(&live))).unwrap();
    assert_eq!(kept.trade.keys().collect::<Vec<_>>(), [&WindowId(1)]);

    let mut unknown = saved.clone();
    let flags = saved.len() - 8;
    unknown[flags] = 0b100;
    assert_eq!(
        LayoutState::decode(&unknown),
        Err(StateError::UnknownFlags(0b100))
    );
    unknown[flags] = 0;
    unknown[flags + 1] = 1;
    assert_eq!(
        LayoutState::decode(&unknown),
        Err(StateError::UnknownFlags(u8::MAX)),
        "a flag beyond the first byte"
    );
}

#[test]
fn a_layout_from_before_trade_mode_reads_and_stays_as_it_was() {
    // Version 1 with the rail hidden, chart 2 alone in window 1 and panel 11 in front there.
    let mut old = b"ACSD\x01\x02".to_vec();
    for second in [2_u64, LIST] {
        old.extend(1_u32.to_le_bytes());
        old.extend(1_u64.to_le_bytes());
        old.extend(second.to_le_bytes());
    }
    let mut state = LayoutState::decode(&old).unwrap();
    assert!(state.trade.is_empty() && !state.show_rail);
    assert_eq!(state.encode(None), old);
    state.trade.insert(WINDOW, TradeLayout::default());
    assert_eq!(state.encode(None), old, "TA needs no new version");
}
