//! `panel.watchlist`: a list of symbols with their last price and change over a day.
//!
//! The app keeps the list, because an edit of it is a step of the workspace's undo history, and gets
//! the prices from the sources (the app's ADR 0006). It hands the panel its rows as app data (the
//! `rows` module). The panel draws them, and tells the app what the user did:
//!
//! - a click on a row, or Enter on the keyboard's, publishes its symbol on `symbol.1` with no link
//!   group, which the app opens on the active chart and the charts linked to it;
//! - an edit of the list publishes on `watchlist.edit.1`: `add`, or `remove`, `up` or `down` and a
//!   symbol. A row's menu has them all, Delete removes the keyboard's row, and Alt with an arrow
//!   moves it.
//!
//! The active chart's symbol keeps the selected row's look. The keyboard has a row of its own, with
//! the focus ring, which the arrow keys move without opening anything. The panel reads no network and
//! no store, and its look comes from theme tokens alone.

use std::borrow::Cow;
use std::cell::RefCell;

use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema};
use achart_sdk::draw::input::{
    Button as MouseButton, Input as InputEvent, Key as KeyName, KeyEvent, KeyState, Modifiers,
    NamedKey, PointerAction,
};
use achart_sdk::draw::semantic;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{LengthToken, Lengths};
use achart_sdk::draw::{Command, Point, Rect};
use achart_sdk::host::bus::{self, SymbolChange};
use achart_sdk::panel::{self, AppData, Cursor, Handled, Popover, TextArea, View, Viewed};
use achart_sdk::{Panel, Permission, Settings};
use achart_ui::{
    Area, Button, ButtonIcon, ButtonKind, Frame, Handler, Icon, Key, List, MenuItem, Response,
    Roles, Rows, Ui, Widget,
};

use crate::draw::{Measured, Pointed, Text, find, middle, row_height, within};
use crate::rows::{Row, row_with};

mod draw;
mod rows;

/// The plugin's id, which is also the source it names on `symbol.1`.
const ID: &str = "panel.watchlist";
/// The topic the panel asks the app to edit the list on, as UTF-8 text.
const EDIT_TOPIC: &str = "watchlist.edit.1";
const LIST: Key = Key::named("watchlist.list");
const MENU: Key = Key::named("watchlist.menu");
const ADD_BUTTON: Key = Key::named("watchlist.add");

/// An edit of the list that the panel asks the app for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Edit {
    /// Let the user pick a symbol to add.
    Add,
    Remove(String),
    /// Swap this symbol with the one above it.
    MoveUp(String),
    /// Swap this symbol with the one below it.
    MoveDown(String),
}

impl Edit {
    /// The edit as the message on [`EDIT_TOPIC`], which the app reads.
    fn to_text(&self) -> String {
        match self {
            Self::Add => "add".to_owned(),
            Self::Remove(symbol) => format!("remove {symbol}"),
            Self::MoveUp(symbol) => format!("up {symbol}"),
            Self::MoveDown(symbol) => format!("down {symbol}"),
        }
    }
}

/// What the widgets send.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    /// The user clicked the row at this index, or moved to it with the keyboard.
    Select(usize),
    Edit(Edit),
}

/// What the last View drew, which an input is about.
#[derive(Clone, Debug)]
struct LastView {
    /// What the host asked for.
    of: View,
    /// The list and its rows, unless it was empty.
    list: Option<semantic::Node>,
    /// Whether the rows had room for their changes.
    has_changes: bool,
    /// Where the open menu is.
    menu: Option<Rect>,
}

/// The watchlist panel.
#[derive(Debug, Default)]
struct Watchlist {
    /// The rows, or `None` until the app hands them over.
    rows: Option<Vec<Row>>,
    /// The symbol of the keyboard's row, or `None` while that is the active chart's.
    mark: Option<String>,
    /// The symbol the user last asked to move, which the list scrolls after.
    moving: Option<String>,
    /// A symbol the next View scrolls to: one that joined the list or moved in it.
    reveal: Option<String>,
    /// The symbol the open menu acts on, or `None` while none is open.
    menu_symbol: Option<String>,
    /// Where the pointer is, while it's over the panel.
    pointer: Option<Point>,
    last_view: Option<LastView>,
    /// Whether the user's last input was a key, so the focus ring shows.
    keyboard: bool,
    measured: RefCell<Measured>,
    ui: Ui,
}

/// The rows as the list reads them: what a screen reader says of each.
struct Spoken<'a>(&'a [Row]);

impl Rows for Spoken<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn row(&self, index: usize) -> Cow<'_, str> {
        self.0.get(index).map_or(Cow::Borrowed(""), |row| {
            let texts = [&row.symbol, row.price_or_dash(), &row.change, &row.lost];
            let said = texts.into_iter().filter(|text| !text.is_empty());
            Cow::Owned(said.collect::<Vec<_>>().join(" "))
        })
    }

    fn key(&self, index: usize) -> Option<Key> {
        self.0.get(index).map(|row| Key::named(&row.symbol))
    }
}

impl Watchlist {
    fn new() -> Self {
        let mut ui = Ui::new();
        ui.set_semantic_tree(true);
        ui.set_roles(Roles {
            row_height: Some(LengthToken::ControlHeight),
            ..Roles::default()
        });
        Self {
            ui,
            ..Self::default()
        }
    }

    fn listed(&self) -> &[Row] {
        self.rows.as_deref().unwrap_or_default()
    }

    fn active(&self) -> Option<&str> {
        let row = self.listed().iter().find(|row| row.is_active)?;
        Some(&row.symbol)
    }

    /// The keyboard's row: the marked one while it's listed, or else the active chart's symbol.
    fn marked(&self) -> Option<usize> {
        let marked = self.mark.as_deref().and_then(|mark| self.place_of(mark));
        marked.or_else(|| self.place_of(self.active()?))
    }

    fn place_of(&self, symbol: &str) -> Option<usize> {
        self.listed().iter().position(|row| row.symbol == symbol)
    }

    /// The panel's name. While prices are old, what became of the connection stands behind it, in any
    /// width: the status bar's word if every price is, such as `Reconnecting`, or else with how many
    /// are, as in `2 reconnecting`. Otherwise it is the period of the changes while they show and
    /// share one, since a chart's own change can be over another.
    fn title(&self) -> String {
        let priced = self.listed().iter().filter(|row| !row.price.is_empty());
        let detail = if let Some(old) = priced.clone().find(|row| row.is_old()) {
            let count = priced.clone().filter(|row| row.lost == old.lost).count();
            if count == priced.count() {
                old.lost.clone()
            } else {
                format!("{count} {}", old.lost.to_lowercase())
            }
        } else {
            let shows_changes = self.last_view.as_ref().is_some_and(|last| last.has_changes);
            let mut changes = priced.filter(|row| !row.change.is_empty()).peekable();
            let has_one = changes.peek().is_some();
            if !(shows_changes && has_one && changes.all(|row| row.is_over_a_day)) {
                return "Watchlist".to_owned();
            }
            "24h".to_owned()
        };
        format!("Watchlist · {detail}")
    }

    /// The list with the keyboard on the row at `marked` and room for `rows_shown`, or a button that
    /// adds a symbol while it's empty.
    fn tree<'a>(
        &self,
        spoken: &'a Spoken<'a>,
        marked: Option<usize>,
        rows_shown: usize,
    ) -> Widget<'a, Message> {
        if spoken.is_empty() {
            // No button until the app handed over its rows, which may not be empty.
            let button = Widget::Button(Button {
                key: ADD_BUTTON,
                label: Cow::Borrowed("Add symbol"),
                icon: ButtonIcon::Before(Icon::PLUS),
                kind: ButtonKind::Quiet,
                on_press: Some(Message::Edit(Edit::Add)),
            });
            return Widget::row(self.rows.is_some().then_some(button).into_iter().collect());
        }
        let list = Widget::List(List {
            key: LIST,
            rows: spoken,
            selected: marked,
            shown: rows_shown.min(spoken.len()),
            label: Cow::Borrowed("Watchlist"),
            on_select: Some(Handler::new(Message::Select)),
        });
        Widget::context_menu(MENU, "Symbol", list, self.menu_items())
    }

    /// What the open menu offers for its symbol.
    fn menu_items(&self) -> Vec<MenuItem<'static, Message>> {
        let Some(symbol) = &self.menu_symbol else {
            return Vec::new();
        };
        let Some(place) = self.place_of(symbol) else {
            return Vec::new();
        };
        let item = |label: &'static str, edit: Edit, enabled: bool| {
            if enabled {
                MenuItem::action(label, Message::Edit(edit))
            } else {
                MenuItem::disabled(label)
            }
        };
        let is_last = place + 1 == self.listed().len();
        vec![
            item("Add symbol", Edit::Add, true),
            MenuItem::separator(),
            item("Move up", Edit::MoveUp(symbol.clone()), place > 0),
            item("Move down", Edit::MoveDown(symbol.clone()), !is_last),
            MenuItem::separator(),
            item("Remove", Edit::Remove(symbol.clone()), true),
        ]
    }

    /// Whether `event` is a secondary press on the open menu, which the widgets would take for one on
    /// the row beneath.
    fn is_press_on_menu(&self, event: &panel::Event) -> bool {
        secondary_press(event)
            .zip(self.menu())
            .is_some_and(|(point, menu)| within(menu, point))
    }

    /// Notes what `event` says before the widgets take it: where the pointer is, whether the user is
    /// on the keyboard, and which row a secondary press opens the menu of.
    fn note(&mut self, event: &panel::Event) {
        match event {
            // The release of a key that closed something else, such as the source picker, isn't the
            // user's move to the keyboard.
            panel::Event::Input(InputEvent::Key(key)) => {
                self.keyboard |= key.state != KeyState::Released;
            }
            panel::Event::Input(InputEvent::Pointer(pointer)) => {
                self.pointer = (pointer.action != PointerAction::Left).then_some(pointer.point);
                self.keyboard &= !matches!(pointer.action, PointerAction::Pressed(_));
            }
            panel::Event::Input(InputEvent::Wheel(_) | InputEvent::Touch(_))
            | panel::Event::Text(_) => {}
        }
        if let Some(point) = secondary_press(event) {
            self.menu_symbol = self.symbol_at(point);
        }
    }

    /// Where the open menu is.
    fn menu(&self) -> Option<Rect> {
        self.last_view.as_ref()?.menu
    }

    /// The list as the last View drew it.
    fn list(&self) -> Option<&semantic::Node> {
        self.last_view.as_ref()?.list.as_ref()
    }

    /// Lays the panel out again to see whether the menu is open after an input, and where, and
    /// forgets its symbol once it closed.
    fn follow_menu(&mut self, lengths: &Lengths, measure: &dyn Measure) -> Result<(), String> {
        if self.menu_symbol.is_some()
            && let Some(last) = &self.last_view
        {
            // A press focuses the panel, though the host says so only with the next View.
            let focused = View {
                focused: true,
                ..last.of
            };
            let _drawn = self.view(&focused, lengths, measure)?;
            if self.menu().is_none() {
                self.menu_symbol = None;
            }
        }
        Ok(())
    }

    /// Moves the keyboard to the active symbol's row if that symbol isn't `before` any more.
    fn follow_active(&mut self, before: Option<&str>) {
        // Removing the active symbol already moved the keyboard to a neighbour, so it stays there.
        let active_was_removed =
            self.active().is_none() && before.is_some_and(|symbol| self.place_of(symbol).is_none());
        if self.active() != before && !active_was_removed {
            self.mark = None;
        }
    }

    /// Scrolls to the symbol that joined the rows since `before`, if one did, or to the one the user
    /// moved if it has another place.
    fn reveal_changed(&mut self, before: &[Row]) {
        let place_before = |symbol: &str| before.iter().position(|row| row.symbol == symbol);
        let is_new = |row: &&Row| place_before(&row.symbol).is_none();
        let mut new = self.listed().iter().filter(is_new);
        let joined = new.next().map(|row| row.symbol.clone());
        let is_only_one = new.next().is_none();
        let has_moved = |symbol: &&String| {
            before.len() == self.listed().len() && self.place_of(symbol) != place_before(symbol)
        };
        let moved = self.moving.as_ref().filter(has_moved).cloned();
        if let Some(symbol) = joined.filter(|_| is_only_one).or(moved) {
            self.reveal = Some(symbol);
        }
    }

    /// The symbol of the row the last View drew at `point`.
    fn symbol_at(&self, point: Point) -> Option<String> {
        row_at(self.list()?, self.listed(), point).map(str::to_owned)
    }

    /// The symbol of the row to light up, where `list` is the list's semantic node: the open menu's,
    /// which covers the rows under the pointer, or else the one under the pointer.
    fn lit(&self, list: &semantic::Node) -> Option<&str> {
        let pointed_at = || row_at(list, self.listed(), self.pointer?);
        self.menu_symbol.as_deref().or_else(pointed_at)
    }

    /// The symbol of the row the last View should have lit up.
    fn lit_now(&self) -> Option<String> {
        self.lit(self.list()?).map(str::to_owned)
    }

    /// Scrolls the list so that `symbol` shows. An `achart-ui` list scrolls only to the row its own
    /// keys move to, so this moves to it with a key from the row before it.
    fn show_row(&mut self, symbol: &str, lengths: &Lengths, measure: &dyn Measure) {
        let Some(place) = self.place_of(symbol) else {
            return;
        };
        let (before, name) = match place.checked_sub(1) {
            Some(before) => (Some(before), NamedKey::ArrowDown),
            None => (None, NamedKey::Home),
        };
        let key = KeyEvent {
            key: KeyName::Named(name),
            unmodified: KeyName::Named(name),
            state: KeyState::Pressed,
            modifiers: Modifiers::NONE,
        };
        let mut ui = std::mem::take(&mut self.ui);
        let focus = ui.focus();
        ui.set_focus(Some(LIST));
        let spoken = Spoken(self.listed());
        let tree = self.tree(&spoken, before, self.rows_shown(lengths));
        let _moved = ui.input(&tree, &InputEvent::Key(key), lengths, measure);
        ui.set_focus(focus);
        drop(tree);
        self.ui = ui;
    }

    /// How many rows the last View has room for.
    fn rows_shown(&self, lengths: &Lengths) -> usize {
        let height = self.last_view.as_ref().map_or(0.0, |last| last.of.height);
        rows_that_fit(height, lengths)
    }

    /// Applies what the widgets sent for `event`, and says what it did.
    fn handled(&mut self, response: Response<Message>, event: &panel::Event) -> Handled {
        let by_key = matches!(event, panel::Event::Input(InputEvent::Key(_)));
        let mut redraw = response.redraw;
        for message in response.messages {
            match message {
                Message::Select(index) => {
                    let symbol = self.listed().get(index).map(|row| row.symbol.clone());
                    if by_key {
                        self.mark = symbol;
                    } else if let Some(symbol) = symbol {
                        self.open(symbol);
                    }
                    redraw = true;
                }
                Message::Edit(edit) => self.ask_for(&edit),
            }
        }
        Handled {
            used: response.used,
            redraw,
            wake: false,
            cursor: abi_cursor(response.cursor),
        }
    }

    /// Asks the app for `edit`.
    fn ask_for(&mut self, edit: &Edit) {
        if let Edit::MoveUp(symbol) | Edit::MoveDown(symbol) = edit {
            self.moving = Some(symbol.clone());
        }
        // Natively there's no host, so the message goes nowhere.
        let _published = bus::publish(EDIT_TOPIC, edit.to_text().as_bytes());
    }

    /// Asks the app to show `symbol` on the active chart, and moves the keyboard to its row. The app
    /// then hands over rows with that one active, unless it couldn't open it.
    fn open(&mut self, symbol: String) {
        self.mark = Some(symbol.clone());
        // Natively there's no host, so the message goes nowhere.
        let _published = bus::publish_message(&SymbolChange {
            source: ID.into(),
            group: None,
            symbol,
        });
    }

    /// Acts on Enter, Delete, Backspace, or Alt with an arrow, on the keyboard's row, while the list
    /// has the keyboard and no menu is open. Returns whether it did.
    fn act_on_marked(&mut self, event: &panel::Event) -> bool {
        let panel::Event::Input(InputEvent::Key(key)) = event else {
            return false;
        };
        if self.menu().is_some() || self.ui.focus() != Some(LIST) {
            return false;
        }
        let Some(place) = self.marked() else {
            return false;
        };
        let symbol_at = |place: usize| Some(self.listed().get(place)?.symbol.clone());
        let Some((symbol, action)) = symbol_at(place).zip(key_action(key)) else {
            return false;
        };
        match action {
            KeyAction::Open => self.open(symbol),
            KeyAction::Remove => {
                // The keyboard stays where it was in the list.
                let before = || symbol_at(place.checked_sub(1)?);
                self.mark = symbol_at(place + 1).or_else(before);
                self.ask_for(&Edit::Remove(symbol));
            }
            KeyAction::MoveUp => {
                self.mark = Some(symbol.clone());
                self.ask_for(&Edit::MoveUp(symbol));
            }
            KeyAction::MoveDown => {
                self.mark = Some(symbol.clone());
                self.ask_for(&Edit::MoveDown(symbol));
            }
        }
        true
    }

    /// Lays the widgets out as `view` asks and draws them, the rows by [`draw::rows`].
    fn draw(&mut self, view: &View, lengths: &Lengths, measure: &dyn Measure) -> Frame {
        let area = Area {
            width: view.width,
            height: view.height,
            // An open menu shows only in a focused area too.
            focused: view.focused && (self.keyboard || self.menu_symbol.is_some()),
        };
        self.measured.get_mut().begin(lengths, measure);
        let mut ui = std::mem::take(&mut self.ui);
        let spoken = Spoken(self.listed());
        let tree = self.tree(&spoken, self.marked(), rows_that_fit(view.height, lengths));
        let mut frame = ui.view(&tree, area, lengths, measure);
        let list = frame
            .semantic
            .as_ref()
            .and_then(|tree| find(tree, semantic::Role::List))
            .cloned();
        let mut has_changes = false;
        if let Some(list) = &list {
            let has_keyboard = view.focused && self.keyboard && ui.focus() == Some(LIST);
            let marked = self.marked().and_then(|place| self.listed().get(place));
            let ringed = marked.filter(|row| {
                let id = Key::named(&row.symbol).0;
                let node = list.children.iter().find(|node| node.id == id);
                // The list also has the rows its edges cut.
                has_keyboard && node.is_some_and(|node| within(list.rect, middle(node.rect)))
            });
            let pointed = Pointed {
                ringed: ringed.map(|row| row.symbol.as_str()),
                lit_up: self.lit(list),
            };
            let text = Text {
                lengths,
                measure,
                measured: &self.measured,
            };
            let rows;
            (rows, has_changes) = draw::rows(list, self.listed(), pointed, text);
            // The list draws its rows in a clip, and a focus ring around itself. That ring is for
            // when no row can have it, as when the keyboard's row is scrolled away.
            let keeps_ring = has_keyboard && ringed.is_none();
            frame
                .commands
                .retain(|command| keeps_ring && !matches!(command, Command::Clip { .. }));
            frame.commands.insert(0, rows);
        }
        drop(tree);
        self.measured.get_mut().end();
        self.ui = ui;
        self.last_view = Some(LastView {
            of: *view,
            list,
            has_changes,
            menu: frame.popover.as_ref().map(|popover| popover.rect),
        });
        frame
    }
}

/// What a key does to the keyboard's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyAction {
    Open,
    Remove,
    MoveUp,
    MoveDown,
}

fn key_action(key: &KeyEvent) -> Option<KeyAction> {
    let KeyName::Named(name) = key.key else {
        return None;
    };
    let alt = key.modifiers
        == Modifiers {
            alt: true,
            ..Modifiers::NONE
        };
    match (key.state, name) {
        (KeyState::Pressed, NamedKey::Enter) => Some(KeyAction::Open),
        (KeyState::Pressed, NamedKey::Delete | NamedKey::Backspace) => Some(KeyAction::Remove),
        (KeyState::Pressed | KeyState::Repeated, NamedKey::ArrowUp) if alt => {
            Some(KeyAction::MoveUp)
        }
        (KeyState::Pressed | KeyState::Repeated, NamedKey::ArrowDown) if alt => {
            Some(KeyAction::MoveDown)
        }
        _ => None,
    }
}

/// Where `event` presses the secondary button, if it does.
fn secondary_press(event: &panel::Event) -> Option<Point> {
    match event {
        panel::Event::Input(InputEvent::Pointer(pointer))
            if pointer.action == PointerAction::Pressed(MouseButton::Secondary) =>
        {
            Some(pointer.point)
        }
        panel::Event::Input(_) | panel::Event::Text(_) => None,
    }
}

/// The symbol of the row that `list`, the list's semantic node, has at `point`.
fn row_at<'r>(list: &semantic::Node, rows: &'r [Row], point: Point) -> Option<&'r str> {
    if !within(list.rect, point) {
        return None;
    }
    let shown = list.children.iter().find(|row| within(row.rect, point))?;
    Some(&row_with(rows, shown.id)?.symbol)
}

/// The most rows [`rows_that_fit`] counts: more than fit in any window.
const MOST_ROWS: usize = 10_000;

/// How many whole rows fit in a panel `height` high, at least one. `lengths` are [`list_lengths`].
fn rows_that_fit(height: f32, lengths: &Lengths) -> usize {
    let row = lengths.length(LengthToken::ControlHeight);
    let mut bottom = 2.0 * lengths.length(LengthToken::FocusWidth) + row;
    for fit in 1..MOST_ROWS {
        bottom += row;
        if bottom > height {
            return fit;
        }
    }
    MOST_ROWS
}

/// `lengths` for the widgets, with a row's height as a control's, which the list takes its rows'
/// height from. The menu doesn't use it.
fn list_lengths(lengths: &Lengths) -> Lengths {
    let mut rows = lengths.clone();
    rows.set_length(LengthToken::ControlHeight, row_height(lengths));
    rows
}

const fn abi_cursor(cursor: achart_ui::Cursor) -> Cursor {
    match cursor {
        achart_ui::Cursor::Arrow => Cursor::Arrow,
        achart_ui::Cursor::Hand => Cursor::Hand,
        achart_ui::Cursor::Text => Cursor::Text,
        achart_ui::Cursor::ResizeLeftRight => Cursor::ResizeLeftRight,
    }
}

impl Node for Watchlist {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        _context: &mut Context<'_>,
        _inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(Vec::new())
    }
}

impl Panel for Watchlist {
    fn app_data(&mut self, data: &AppData) -> Result<(), String> {
        if let Some(rows) = rows::read(data)? {
            let active = self.active().map(str::to_owned);
            let before = self.rows.replace(rows);
            self.follow_active(active.as_deref());
            if let Some(before) = before {
                self.reveal_changed(&before);
            }
        }
        Ok(())
    }

    fn view(
        &mut self,
        view: &View,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Viewed, String> {
        let lengths = &list_lengths(lengths);
        let mut frame = self.draw(view, lengths, measure);
        if self.menu().is_none()
            && let Some(symbol) = self.reveal.take()
        {
            self.show_row(&symbol, lengths, measure);
            frame = self.draw(view, lengths, measure);
        }
        Ok(Viewed {
            commands: frame.commands,
            title: self.title(),
            text_area: frame.text_area.map(|area| TextArea {
                field: area.field,
                caret: area.caret,
            }),
            popover: frame.popover.map(|popover| Popover {
                rect: popover.rect,
                commands: popover.commands,
            }),
        })
    }

    fn input(
        &mut self,
        event: &panel::Event,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Handled, String> {
        if self.is_press_on_menu(event) {
            return Ok(Handled {
                used: true,
                ..Handled::default()
            });
        }
        let lit = self.lit_now();
        self.note(event);
        let mut handled = if self.act_on_marked(event) {
            Handled {
                used: true,
                redraw: true,
                ..Handled::default()
            }
        } else {
            let mut ui = std::mem::take(&mut self.ui);
            let spoken = Spoken(self.listed());
            let lengths = &list_lengths(lengths);
            let tree = self.tree(&spoken, self.marked(), self.rows_shown(lengths));
            let response = match event {
                panel::Event::Input(input) => ui.input(&tree, input, lengths, measure),
                panel::Event::Text(text) => ui.text(&tree, text, lengths, measure),
            };
            drop(tree);
            self.ui = ui;
            self.handled(response, event)
        };
        let menu = self.menu();
        self.follow_menu(lengths, measure)?;
        handled.redraw |= self.menu() != menu || self.lit_now() != lit;
        Ok(handled)
    }
}

/// Builds the watchlist, which has no settings: the app hands it its rows.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's panel functions return a Result"
)]
fn watchlist(_settings: &Settings) -> Result<Watchlist, String> {
    Ok(Watchlist::new())
}

achart_sdk::panel_plugin!(
    watchlist,
    id = "panel.watchlist",
    name = "Watchlist",
    permissions = [Permission::Bus {
        publish: &[bus::SYMBOL, EDIT_TOPIC],
        subscribe: &[],
    }]
);

#[cfg(test)]
mod tests;
