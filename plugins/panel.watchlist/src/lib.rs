//! `panel.watchlist`: a list of symbols with their last price and change over a day.
//!
//! The app keeps the list, because adding and removing a symbol are steps of the workspace's
//! undo history and the prices come from other plugins' sources (the app's ADR 0006). The panel
//! gets its rows in its settings, and one input port for each row with a source. It draws them,
//! and tells the app what the user did:
//!
//! - a click on a row, or Enter on the marked one, publishes its symbol on `symbol.1` with no link
//!   group, which the app opens on the active chart and the charts linked to it;
//! - "Add symbol" and "Remove" publish on `watchlist.edit.1`.
//!
//! The app publishes the active chart's symbol on `watchlist.active.1`, and the panel marks its
//! row. The arrow keys move the mark without opening anything.
//! The panel reads no network and no store, and its look comes from theme tokens alone.

use std::borrow::Cow;
use std::cell::RefCell;

use achart_sdk::core::{
    Change, ColumnSpec, ColumnType, Context, Input, Node, NodeError, Schema, Timestamp,
};
use achart_sdk::draw::input::{
    Button as MouseButton, Input as InputEvent, Key as KeyName, KeyState, NamedKey, PointerAction,
};
use achart_sdk::draw::semantic;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{LengthToken, Lengths};
use achart_sdk::draw::{Point, Rect};
use achart_sdk::host::bus::{self, Subscription, SymbolChange};
use achart_sdk::panel::{self, Cursor, Handled, Popover, TextArea, View, Viewed};
use achart_sdk::{Panel, Permission, Settings};
use achart_ui::{
    Area, Axis, Button, ButtonIcon, ButtonKind, Gap, Handler, Icon, Key, List, MenuItem, Response,
    Roles, Rows, Stack, Ui, Widget,
};

use crate::columns::{Columns, Measured, Shown, Text, find};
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
    /// The user clicked the row at this index, or moved to it with the keyboard.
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
    /// The symbol the user moved the mark to with the keyboard, until they open one or the
    /// active chart shows another.
    mark: Option<String>,
    /// The app's messages naming it. `None` in a native test, which has no host to ask.
    active_feed: Option<Subscription>,
    /// The symbol the open menu acts on, or `None` while none is open.
    menu_symbol: Option<String>,
    /// Where the menu is.
    menu: Option<Rect>,
    /// The time of the last update, which tells an old price.
    now: Timestamp,
    /// How many rows the last View had room for. An input lays the same tree out.
    rows_shown: usize,
    /// The last View, to lay out again after an input.
    last_view: Option<View>,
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
            mark: None,
            active_feed,
            menu_symbol: None,
            menu: None,
            now: Timestamp(0),
            rows_shown: 0,
            last_view: None,
            list: None,
            keyboard: false,
            measured: RefCell::default(),
            ui,
        }
    }

    /// The marked row: where the keyboard is, or else the active chart's symbol.
    fn marked(&self) -> Option<usize> {
        let marked = self.mark.as_ref().or(self.active.as_ref())?;
        self.rows.iter().position(|row| row.symbol == *marked)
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

    /// The rows above the button that adds one.
    fn tree<'a>(&self, symbols: &'a Symbols<'a>) -> Widget<'a, Message> {
        let list = Widget::List(List {
            key: LIST,
            rows: symbols,
            selected: self.marked(),
            shown: self.rows_shown.min(self.rows.len()),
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
    /// and which row a secondary click opens the menu of. Returns whether the event ends here: a
    /// secondary press on the open menu, which the widgets would take for one on the row beneath.
    fn note(&mut self, event: &panel::Event) -> bool {
        let press = match event {
            panel::Event::Input(InputEvent::Key(_)) => {
                self.keyboard = true;
                return false;
            }
            panel::Event::Input(InputEvent::Pointer(pointer)) => pointer,
            panel::Event::Input(InputEvent::Wheel(_) | InputEvent::Touch(_))
            | panel::Event::Text(_) => return false,
        };
        let PointerAction::Pressed(button) = press.action else {
            return false;
        };
        self.keyboard = false;
        if button != MouseButton::Secondary {
            return false;
        }
        if self.menu.is_some_and(|menu| within(menu, press.point)) {
            return true;
        }
        self.menu_symbol = self.symbol_at(press.point);
        false
    }

    /// Lays the panel out again to see whether the menu is open after an input, and where, and
    /// forgets its symbol once it closed.
    fn follow_menu(&mut self, lengths: &Lengths, measure: &dyn Measure) -> Result<(), String> {
        if self.menu_symbol.is_some()
            && let Some(view) = self.last_view
        {
            // A press focuses the panel, though the host says so only with the next View.
            let _drawn = self.view(
                &View {
                    focused: true,
                    ..view
                },
                lengths,
                measure,
            )?;
            if self.menu.is_none() {
                self.menu_symbol = None;
            }
        }
        Ok(())
    }

    /// The symbol of the row the last View drew at `point`.
    fn symbol_at(&self, point: Point) -> Option<String> {
        let list = self.list.as_ref().filter(|list| within(list.rect, point))?;
        let id = list.children.iter().find(|row| within(row.rect, point))?.id;
        self.row_with(id).map(|row| row.symbol.clone())
    }

    /// The row whose semantic node has `id`.
    fn row_with(&self, id: u64) -> Option<&Row> {
        self.rows.iter().find(|row| Key::named(&row.symbol).0 == id)
    }

    /// Applies what the widgets sent for `event`, and says what it did.
    fn handled(&mut self, response: Response<Message>, event: &panel::Event) -> Handled {
        let by_key = matches!(event, panel::Event::Input(InputEvent::Key(_)));
        let mut redraw = response.redraw;
        for message in response.messages {
            match message {
                Message::Select(index) => {
                    let symbol = self.rows.get(index).map(|row| row.symbol.clone());
                    if by_key {
                        self.mark = symbol;
                    } else if let Some(symbol) = symbol {
                        self.open(symbol);
                    }
                    redraw = true;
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

    /// Asks the app to show `symbol` on the active chart.
    fn open(&mut self, symbol: String) {
        // Natively there's no host, so the message goes nowhere.
        let _published = bus::publish_message(&SymbolChange {
            source: ID.into(),
            group: None,
            symbol: symbol.clone(),
        });
        // Marked at once. The app names the active symbol again if it couldn't open this one.
        self.mark = None;
        self.active = Some(symbol);
    }

    /// Acts on Enter, Delete or Backspace on the marked row, while the list has the keyboard and
    /// no menu is open. Returns whether it did.
    fn act_on_marked(&mut self, event: &panel::Event) -> bool {
        let panel::Event::Input(InputEvent::Key(key)) = event else {
            return false;
        };
        if key.state != KeyState::Pressed || self.menu.is_some() || self.ui.focus() != Some(LIST) {
            return false;
        }
        let Some(symbol) = self
            .marked()
            .and_then(|index| self.rows.get(index))
            .map(|row| row.symbol.clone())
        else {
            return false;
        };
        if key.key == KeyName::Named(NamedKey::Enter) {
            self.open(symbol);
            return true;
        }
        let deletes = matches!(
            key.key,
            KeyName::Named(NamedKey::Delete | NamedKey::Backspace)
        );
        if deletes {
            ask_to_edit(&format!("{REMOVE}{symbol}"));
        }
        deletes
    }
}

/// Asks the app for `edit` on [`EDIT_TOPIC`].
fn ask_to_edit(edit: &str) {
    // Natively there's no host, so the message goes nowhere.
    let _published = bus::publish(EDIT_TOPIC, edit.as_bytes());
}

fn within(rect: Rect, point: Point) -> bool {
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
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        self.now = context.now();
        if let Some(feed) = &mut self.active_feed {
            while let Some(message) = feed.next_message() {
                let symbol = message.ok().and_then(|text| String::from_utf8(text).ok());
                if symbol != self.active {
                    self.active = symbol;
                    self.mark = None;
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
        self.rows_shown = rows_that_fit(view.height, lengths);
        self.last_view = Some(*view);
        let (columns, symbols) = self.lay_out(area, text);
        let tree = self.tree(&symbols);
        let mut frame = ui.view(&tree, area, lengths, measure);
        if let Some(tree) = &frame.semantic {
            let shown = |id| {
                let quote = self.quote(self.row_with(id)?)?;
                let old = quote.is_old(self.now);
                Some(Shown { quote, old })
            };
            frame
                .commands
                .extend(columns::draw(tree, columns, text, shown));
        }
        drop(tree);
        drop(symbols);
        self.measured.get_mut().end();
        self.ui = ui;
        let list = |tree| find(tree, semantic::Role::List);
        self.list = frame.semantic.as_ref().and_then(list).cloned();
        self.menu = frame.popover.as_ref().map(|popover| popover.rect);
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
        if self.note(event) {
            return Ok(Handled {
                used: true,
                ..Handled::default()
            });
        }
        let mut handled = if self.act_on_marked(event) {
            Handled {
                used: true,
                redraw: true,
                ..Handled::default()
            }
        } else {
            let mut ui = std::mem::take(&mut self.ui);
            let symbols = Symbols {
                rows: &self.rows,
                shown: Vec::new(),
            };
            let tree = self.tree(&symbols);
            let response = match event {
                panel::Event::Input(input) => ui.input(&tree, input, lengths, measure),
                panel::Event::Text(text) => ui.text(&tree, text, lengths, measure),
            };
            drop(tree);
            self.ui = ui;
            self.handled(response, event)
        };
        let menu = self.menu;
        self.follow_menu(lengths, measure)?;
        handled.redraw |= self.menu != menu;
        Ok(handled)
    }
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
