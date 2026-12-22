//! `panel.watchlist`: a list of symbols with their last price and change over a day.
//!
//! The app keeps the list, because adding and removing a symbol are steps of the workspace's
//! undo history and the prices come from other plugins' sources (the app's ADR 0006). The panel
//! gets its rows in its settings, and one input port for each row with a source. It draws them,
//! and tells the app what the user did:
//!
//! - a click on a row publishes its symbol on `symbol.1` with no link group, which the app opens
//!   on the active chart and the charts linked to it;
//! - "Add symbol" and "Remove" publish on [`EDIT_TOPIC`].
//!
//! The app publishes the active chart's symbol on [`ACTIVE_TOPIC`], and the panel marks its row.
//! The panel reads no network and no store, and its look comes from theme tokens alone.

use std::borrow::Cow;
use std::cell::RefCell;

use achart_sdk::core::{Change, ColumnSpec, ColumnType, Context, Input, Node, NodeError, Schema};
use achart_sdk::draw::Point;
use achart_sdk::draw::input::{
    Button as MouseButton, Input as InputEvent, Key as KeyName, KeyState, NamedKey, PointerAction,
};
use achart_sdk::draw::semantic;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{LengthToken, Lengths};
use achart_sdk::host::bus::{self, Subscription, SymbolChange};
use achart_sdk::panel::{self, Cursor, Handled, Popover, TextArea, View, Viewed};
use achart_sdk::{Panel, Permission, Settings};
use achart_ui::{
    Area, Axis, Button, ButtonIcon, ButtonKind, Gap, Handler, Icon, Key, List, MenuItem, Response,
    Roles, Rows, Stack, Ui, Widget,
};

use crate::columns::{Columns, Measured, Text, find_list};
use crate::quote::{Quote, quote_of};

mod columns;
mod quote;

/// The plugin's id, which is also the source it names on `symbol.1`.
const ID: &str = "panel.watchlist";
/// The topic the panel asks the app to edit the list on: [`ADD`], or [`REMOVE`] and a symbol.
const EDIT_TOPIC: &str = "watchlist.edit.1";
/// The topic the app names the active chart's symbol on, as UTF-8 text.
const ACTIVE_TOPIC: &str = "watchlist.active.1";
/// The message that asks the app to let the user pick a symbol to add.
const ADD: &str = "add";
/// What a message that asks the app to remove a symbol starts with.
const REMOVE: &str = "remove ";
/// The setting that holds the rows, one a line: [`FED`] or [`UNFED`], then the symbol.
const ROWS: &str = "rows";
/// Starts the line of a row whose bars arrive on the next input port.
const FED: char = '+';
/// Starts the line of a row without a source, which has no port and no price.
const UNFED: char = '-';

const LIST: Key = Key::named("watchlist.list");
const MENU: Key = Key::named("watchlist.menu");
const ADD_BUTTON: Key = Key::named("watchlist.add");

/// One listed symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    symbol: String,
    /// The input port its bars arrive on, or `None` without a source.
    port: Option<usize>,
}

/// What the widgets send.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    /// Show the symbol of the row at this index on the active chart.
    Select(usize),
    Remove(String),
    Add,
}

/// The watchlist panel.
#[derive(Debug)]
struct Watchlist {
    rows: Vec<Row>,
    /// The quote of each port, `None` before its first bars.
    quotes: Vec<Option<Quote>>,
    /// The active chart's symbol, whose row is marked.
    active: Option<String>,
    /// The app's messages naming it. `None` in a native test, which has no host to ask.
    active_feed: Option<Subscription>,
    /// The symbol whose row the user last secondary-clicked, which the menu acts on.
    menu_symbol: Option<String>,
    /// Where the list and its rows were at the last View, for the menu's row.
    list: Option<semantic::Node>,
    /// Whether the user's last input was a key, so the focus ring shows. After a click the marked
    /// row says enough.
    keyboard: bool,
    measured: RefCell<Measured>,
    ui: Ui,
}

/// The rows as the list shows them: the symbols, cut to their column.
struct Symbols<'a> {
    rows: &'a [Row],
    shown: Vec<String>,
}

impl Rows for Symbols<'_> {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn row(&self, index: usize) -> Cow<'_, str> {
        Cow::Borrowed(self.shown.get(index).map_or("", String::as_str))
    }

    fn key(&self, index: usize) -> Option<Key> {
        self.rows.get(index).map(|row| Key::named(&row.symbol))
    }
}

impl Watchlist {
    fn new(rows: Vec<Row>, active_feed: Option<Subscription>) -> Self {
        let mut ui = Ui::new();
        ui.set_semantic_tree(true);
        ui.set_roles(Roles {
            row_height: Some(LengthToken::ControlHeight),
            ..Roles::default()
        });
        Self {
            quotes: vec![None; ports(&rows)],
            rows,
            active: None,
            active_feed,
            menu_symbol: None,
            list: None,
            keyboard: false,
            measured: RefCell::default(),
            ui,
        }
    }

    fn quote(&self, row: &Row) -> Option<&Quote> {
        self.quotes.get(row.port?)?.as_ref()
    }

    /// The columns and the symbols cut to fit them, in a panel of `area`.
    fn lay_out(&self, area: Area, text: Text<'_>) -> (Columns, Symbols<'_>) {
        let quotes: Vec<Option<&Quote>> = self.rows.iter().map(|row| self.quote(row)).collect();
        let ring = text.lengths.length(LengthToken::FocusWidth);
        let symbols = self.rows.iter().map(|row| row.symbol.as_str());
        let columns = Columns::fit(area.width - 2.0 * ring, symbols, &quotes, text);
        let shown = self
            .rows
            .iter()
            .map(|row| text.fitted(&row.symbol, columns.symbol))
            .collect();
        (
            columns,
            Symbols {
                rows: &self.rows,
                shown,
            },
        )
    }

    /// The rows above the button that adds one. `shown` is how many rows fit at once.
    fn tree<'a>(&self, symbols: &'a Symbols<'a>, shown: usize) -> Widget<'a, Message> {
        let selected = self
            .rows
            .iter()
            .position(|row| Some(&row.symbol) == self.active.as_ref());
        let list = Widget::List(List {
            key: LIST,
            rows: symbols,
            selected,
            shown: shown.min(self.rows.len()),
            label: Cow::Borrowed("Watchlist"),
            on_select: Some(Handler::new(Message::Select)),
        });
        let items = self
            .menu_symbol
            .iter()
            .map(|symbol| MenuItem::action("Remove", Message::Remove(symbol.clone())))
            .collect();
        let mut children = Vec::new();
        if !self.rows.is_empty() {
            children.push(Widget::context_menu(MENU, "Symbol", list, items));
        }
        children.push(Widget::row(vec![Widget::Button(Button {
            key: ADD_BUTTON,
            label: Cow::Borrowed("Add symbol"),
            icon: ButtonIcon::Before(Icon::PLUS),
            kind: ButtonKind::Quiet,
            on_press: Some(Message::Add),
        })]));
        Widget::Stack(Stack {
            axis: Axis::Column,
            gap: Gap::Small,
            padding: Gap::None,
            children,
        })
    }

    /// Notes what `event` says before the widgets take it: whether the user is on the keyboard,
    /// and which row a secondary click opens the menu of.
    fn note(&mut self, event: &panel::Event) {
        let panel::Event::Input(input) = event else {
            return;
        };
        match input {
            InputEvent::Key(_) => self.keyboard = true,
            InputEvent::Pointer(pointer) => {
                if let PointerAction::Pressed(button) = pointer.action {
                    self.keyboard = false;
                    if button == MouseButton::Secondary {
                        self.menu_symbol = self.symbol_at(pointer.point);
                    }
                }
            }
            InputEvent::Wheel(_) | InputEvent::Touch(_) => {}
        }
    }

    /// The symbol of the row the last View drew at `point`.
    fn symbol_at(&self, point: Point) -> Option<String> {
        let list = self.list.as_ref().filter(|list| holds(list, point))?;
        let id = list.children.iter().find(|row| holds(row, point))?.id;
        self.row_with(id).map(|row| row.symbol.clone())
    }

    /// The row whose semantic node has `id`.
    fn row_with(&self, id: u64) -> Option<&Row> {
        self.rows.iter().find(|row| Key::named(&row.symbol).0 == id)
    }

    /// Applies what the widgets sent, and says what the event did.
    fn handled(&mut self, response: Response<Message>) -> Handled {
        let mut redraw = response.redraw;
        for message in response.messages {
            match message {
                Message::Select(index) => {
                    let Some(row) = self.rows.get(index) else {
                        continue;
                    };
                    // Marked at once. The app names the active symbol again if it couldn't open
                    // this one.
                    self.active = Some(row.symbol.clone());
                    redraw = true;
                    // Natively there's no host, so the message goes nowhere.
                    let _published = bus::publish_message(&SymbolChange {
                        source: ID.into(),
                        group: None,
                        symbol: row.symbol.clone(),
                    });
                }
                Message::Remove(symbol) => ask_to_edit(&format!("{REMOVE}{symbol}")),
                Message::Add => ask_to_edit(ADD),
            }
        }
        Handled {
            used: response.used,
            redraw,
            wake: false,
            cursor: abi_cursor(response.cursor),
        }
    }

    /// The row Delete or Backspace removes: the marked one, while the list has the keyboard.
    fn removed_by(&self, event: &InputEvent) -> Option<Message> {
        let InputEvent::Key(key) = event else {
            return None;
        };
        let deletes = matches!(
            key.key,
            KeyName::Named(NamedKey::Delete | NamedKey::Backspace)
        );
        if !deletes || key.state != KeyState::Pressed || self.ui.focus() != Some(LIST) {
            return None;
        }
        let row = self
            .rows
            .iter()
            .find(|row| Some(&row.symbol) == self.active.as_ref())?;
        Some(Message::Remove(row.symbol.clone()))
    }
}

/// Asks the app for `edit` on [`EDIT_TOPIC`].
fn ask_to_edit(edit: &str) {
    // Natively there's no host, so the message goes nowhere.
    let _published = bus::publish(EDIT_TOPIC, edit.as_bytes());
}

fn holds(node: &semantic::Node, point: Point) -> bool {
    let rect = node.rect;
    (rect.x..rect.x + rect.width).contains(&point.x)
        && (rect.y..rect.y + rect.height).contains(&point.y)
}

/// How many rows fit above the button in a panel `height` high, at least one.
fn rows_that_fit(height: f32, lengths: &Lengths) -> usize {
    let row = lengths.length(LengthToken::ControlHeight).max(1.0);
    let used = row
        + lengths.length(LengthToken::SmallSpace)
        + 2.0 * lengths.length(LengthToken::FocusWidth);
    let mut fit = 1;
    let mut bottom = used + row;
    while bottom + row <= height {
        bottom += row;
        fit += 1;
    }
    fit
}

/// How many input ports `rows` need: one for each row with a source.
fn ports(rows: &[Row]) -> usize {
    rows.iter().filter(|row| row.port.is_some()).count()
}

/// The rows the setting [`ROWS`] holds. A line that starts with neither mark is skipped.
fn read_rows(text: &str) -> Vec<Row> {
    let mut port = 0;
    let mut rows = Vec::new();
    for line in text.lines() {
        if let Some(symbol) = line.strip_prefix(FED) {
            rows.push(Row {
                symbol: symbol.to_owned(),
                port: Some(port),
            });
            port += 1;
        } else if let Some(symbol) = line.strip_prefix(UNFED) {
            rows.push(Row {
                symbol: symbol.to_owned(),
                port: None,
            });
        }
    }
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
    /// Bars with a close, keyed by time, for each row with a source.
    fn inputs(&self) -> Vec<Schema> {
        let bars = Schema {
            columns: vec![ColumnSpec::new("close", ColumnType::F64)],
            key: Some(ColumnType::Timestamp),
            tags: Vec::new(),
        };
        vec![bars; ports(&self.rows)]
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        if let Some(feed) = &mut self.active_feed {
            while let Some(message) = feed.next_message() {
                if let Ok(symbol) = message {
                    self.active = String::from_utf8(symbol).ok();
                }
            }
        }
        for (input, quote) in inputs.iter().zip(&mut self.quotes) {
            if !input.changes.is_empty() {
                *quote = quote_of(input.dataset);
            }
        }
        Ok(Vec::new())
    }
}

impl Panel for Watchlist {
    fn view(
        &mut self,
        view: &View,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Viewed, String> {
        let area = Area {
            width: view.width,
            height: view.height,
            // An open menu shows only in a focused area too.
            focused: view.focused && (self.keyboard || self.menu_symbol.is_some()),
        };
        self.measured.get_mut().begin(lengths, measure);
        let text = Text {
            lengths,
            measure,
            measured: &self.measured,
        };
        let mut ui = std::mem::take(&mut self.ui);
        let (columns, symbols) = self.lay_out(area, text);
        let tree = self.tree(&symbols, rows_that_fit(view.height, lengths));
        let mut frame = ui.view(&tree, area, lengths, measure);
        if let Some(tree) = &frame.semantic {
            let quote = |id| self.quote(self.row_with(id)?);
            frame
                .commands
                .extend(columns::draw(tree, columns, text, quote));
        }
        drop(tree);
        drop(symbols);
        self.measured.get_mut().end();
        self.ui = ui;
        self.list = frame.semantic.as_ref().and_then(find_list).cloned();
        Ok(Viewed {
            commands: frame.commands,
            title: "Watchlist".into(),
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
        self.note(event);
        let mut ui = std::mem::take(&mut self.ui);
        // The input lays the tree out again, so it needs the same rows as the last View.
        let shown = self
            .list
            .as_ref()
            .map_or(0, |list| shown_rows(list, lengths));
        let symbols = Symbols {
            rows: &self.rows,
            shown: Vec::new(),
        };
        let tree = self.tree(&symbols, shown);
        let mut response = match event {
            panel::Event::Input(input) => ui.input(&tree, input, lengths, measure),
            panel::Event::Text(text) => ui.text(&tree, text, lengths, measure),
        };
        drop(tree);
        self.ui = ui;
        if let panel::Event::Input(input) = event
            && !response.used
            && let Some(remove) = self.removed_by(input)
        {
            response.used = true;
            response.messages.push(remove);
        }
        Ok(self.handled(response))
    }
}

/// How many whole rows the list the last View drew shows at once.
fn shown_rows(list: &semantic::Node, lengths: &Lengths) -> usize {
    let row = lengths.length(LengthToken::ControlHeight).max(1.0);
    let mut shown = 0;
    let mut bottom = row;
    // Half a row of slack, so rounding can't lose the last one.
    while bottom <= list.rect.height + row / 2.0 {
        bottom += row;
        shown += 1;
    }
    shown
}

/// Builds the watchlist from the rows the app gives it. With none it shows only its button, as
/// when a shell opens it before the app has filled it.
///
/// # Errors
///
/// If the rows aren't text.
fn watchlist(settings: &Settings) -> Result<Watchlist, String> {
    let rows = match settings.get(ROWS) {
        Some(_) => read_rows(settings.str(ROWS)?),
        None => Vec::new(),
    };
    Ok(Watchlist::new(rows, bus::subscribe(ACTIVE_TOPIC).ok()))
}

achart_sdk::panel_plugin!(
    watchlist,
    id = "panel.watchlist",
    name = "Watchlist",
    permissions = [Permission::Bus {
        publish: &[bus::SYMBOL, EDIT_TOPIC],
        subscribe: &[ACTIVE_TOPIC],
    }]
);

#[cfg(test)]
mod tests;
