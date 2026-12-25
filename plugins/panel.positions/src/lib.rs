//! `panel.positions`: what an account holds, its orders, its balances and what became of its orders.
//!
//! The panel reads a broker's outputs (engine ADR 0105) and the last price from the bars, and the app
//! tells it which market they are of (the `market` module). It only shows them: no key, no order and
//! no address goes through it, and it reads no network and no store.
//!
//! A value the broker doesn't give shows as a dash. In a narrow panel whole columns go, in the order
//! the table's heads say, and never a digit of a number.

use std::borrow::Cow;
use std::cell::RefCell;

use achart_plugin_account_view::books::{self, Books, Changed};
use achart_plugin_account_view::market::{self, Broker};
use achart_plugin_account_view::pen::{Measured, Pen};
use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema};
use achart_sdk::draw::input::{
    Input as InputEvent, KeyState, Modifiers, PointerAction, WheelDelta, WheelEvent,
};
use achart_sdk::draw::semantic::{self, Role, Sort};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{LengthToken, Lengths};
use achart_sdk::draw::{Command, Point, Rect};
use achart_sdk::panel::{self, AppData, Cursor, Handled, View, Viewed};
use achart_sdk::{Panel, Settings};
use achart_ui::{Area, Axis, Column, Gap, Handler, Key, Roles, Stack, TableRows, Ui, Widget};

use crate::draw::{Around, Place, TabLabel, find};
use crate::table::{Sorted, Tab, Table};

mod draw;
mod reason;
mod table;

const TABS: Key = Key::named("positions.tabs");
const TABLE: Key = Key::named("positions.table");
/// The length the widgets take the rows' height from. No theme's value of it reaches them.
const ROW_HEIGHT: LengthToken = LengthToken::PaletteRowHeight;
/// The most rows [`rows_that_fit`] counts: more than fit in any window.
const MOST_ROWS: usize = 10_000;

/// What the widgets send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Message {
    ChooseTab(usize),
    /// The column at this index of those on show.
    Sort(usize),
    Mark(usize),
}

/// The positions panel.
#[derive(Debug, Default)]
struct Positions {
    broker: Broker,
    books: Books,
    tab: Tab,
    /// How each tab's table is sorted, or `None` in its own order.
    sorted: [Option<Sorted>; Tab::ALL.len()],
    /// The table of the chosen tab, or `None` once what it shows changed.
    table: Option<Table>,
    /// The rows that were on show when the account changed under a table that is scrolled, with how
    /// far down each was. The next View puts them back there.
    held: Vec<(Key, f32)>,
    /// The keyboard's row, once the user went to one.
    mark: Option<Key>,
    /// Where the pointer is, while it's over the panel.
    pointer: Option<Point>,
    /// Whether the user's last input was a key, so the focus ring shows.
    keyboard: bool,
    /// What the host last asked for, and the widgets of that View.
    last_view: Option<(View, semantic::Node)>,
    measured: RefCell<Measured>,
    ui: Ui,
}

/// A table as the widgets read it, with the columns on show.
struct Spoken<'a> {
    table: &'a Table,
    places: &'a [Place],
}

impl Spoken<'_> {
    /// Puts what a screen reader says of each cell into `root`, the widgets' tree.
    fn say(&self, root: &mut semantic::Node) {
        if root.role != Role::Table {
            for child in &mut root.children {
                self.say(child);
            }
            return;
        }
        for row in &mut root.children {
            let mut lines = self.table.lines.iter();
            let Some(line) = lines.find(|line| line.key.0 == row.id) else {
                continue;
            };
            for (node, place) in row.children.iter_mut().zip(self.places) {
                if let Some(cell) = line.cells.get(place.column) {
                    node.value.clone_from(&cell.written().spoken);
                }
            }
        }
    }
}

impl TableRows for Spoken<'_> {
    fn len(&self) -> usize {
        self.table.lines.len()
    }

    /// Nothing: the panel draws the cells itself, so the widgets would only measure and cut each.
    fn cell(&self, _row: usize, _column: usize) -> Cow<'_, str> {
        Cow::Borrowed("")
    }

    fn key(&self, index: usize) -> Option<Key> {
        self.table.lines.get(index).map(|line| line.key)
    }
}

impl Positions {
    fn new() -> Self {
        let mut ui = Ui::new();
        ui.set_semantic_tree(true);
        ui.set_roles(Roles {
            row_height: Some(ROW_HEIGHT),
            ..Roles::default()
        });
        Self {
            ui,
            ..Self::default()
        }
    }

    /// The broker, or one that loads until its own rows are here.
    fn broker(&self) -> &Broker {
        self.broker.with(&self.books)
    }

    /// Whether there is an account to show.
    fn is_ready(&self) -> bool {
        matches!(self.broker(), Broker::Ready(_))
    }

    /// What stands in place of a table: why there is none, or that it has no rows. It is empty for the
    /// moment before the account is known, so nothing flashes by, and where no column fits.
    fn note(&self, spoken: &Spoken<'_>) -> Option<&'static str> {
        match self.broker() {
            Broker::Unknown => Some(""),
            Broker::Missing => Some("No broker"),
            Broker::KeyNeeded => Some("Key needed"),
            Broker::Loading => Some("Loading"),
            Broker::Unreadable => Some("Account unreadable"),
            Broker::InUse => Some("Account in use"),
            Broker::Ready(_) if spoken.is_empty() => Some(table::empty(self.tab, &self.books)),
            Broker::Ready(_) => spoken.places.is_empty().then_some(""),
        }
    }

    /// The table of the chosen tab, sorted as the user asked.
    fn table(&self) -> Table {
        let Broker::Ready(market) = self.broker() else {
            return Table::default();
        };
        let mut table = Table::of(self.tab, &self.books, market);
        if let Some(sorted) = self.sorting() {
            table.sort(sorted);
        }
        table
    }

    /// The tabs' names with what each counts.
    fn labels(&self) -> [TabLabel<'static>; Tab::ALL.len()] {
        Tab::ALL.map(|tab| TabLabel {
            name: tab.name(),
            count: match self.broker() {
                Broker::Ready(market) => table::count(tab, &self.books, market),
                Broker::Unknown
                | Broker::Missing
                | Broker::KeyNeeded
                | Broker::Loading
                | Broker::Unreadable
                | Broker::InUse => None,
            },
            is_chosen: tab == self.tab,
            is_ringed: false,
        })
    }

    /// The index of the keyboard's row: the first until the user goes to another.
    fn marked(&self, table: &Table) -> Option<usize> {
        let mut lines = table.lines.iter();
        let marked = lines.position(|line| Some(line.key) == self.mark);
        marked.or_else(|| (!table.lines.is_empty()).then_some(0))
    }

    /// The widgets: the tabs, and under them `spoken`'s table unless something stands in its place.
    fn tree<'a>(
        &self,
        spoken: &'a Spoken<'a>,
        view: &View,
        lengths: &Lengths,
    ) -> Widget<'a, Message> {
        let options = self.labels().map(|label| {
            Cow::Owned(match label.count {
                // The two spaces take the room of the one the panel draws.
                Some(count) => format!("{}  {count}", label.name),
                None => label.name.to_owned(),
            })
        });
        let chosen = self.tab as usize;
        let tabs = Widget::segmented(TABS, "Account", options.into(), chosen, Message::ChooseTab);
        let row = Stack {
            axis: Axis::Row,
            // As far as the first tab stands from the panel's edge.
            gap: Gap::Large,
            padding: Gap::None,
            children: vec![Widget::text(""), tabs],
        };
        let mut children = vec![Widget::Stack(row)];
        if let Some(note) = self.note(spoken) {
            children.push(Widget::text(note));
        } else {
            children.push(Widget::Table(achart_ui::Table {
                key: TABLE.child(chosen as u64),
                columns: self.columns(spoken, view.width),
                rows: spoken,
                selected: self.marked(spoken.table),
                shown: rows_that_fit(view.height, lengths).min(spoken.len()),
                label: Cow::Borrowed(self.tab.name()),
                on_select: Some(Handler::new(Message::Mark)),
                on_sort: Some(Handler::new(Message::Sort)),
                on_resize: None,
            }));
        }
        Widget::Stack(Stack {
            axis: Axis::Column,
            gap: Gap::None,
            padding: Gap::None,
            children,
        })
    }

    /// The columns on show, which part in the middle of the space between two, in a panel `width`
    /// wide.
    fn columns(&self, spoken: &Spoken<'_>, width: f32) -> Vec<Column<'static>> {
        let places = spoken.places.iter();
        let next = spoken.places.iter().skip(1).map(Some).chain([None]);
        let mut left = 0.0;
        places
            .zip(next)
            .map(|(place, next)| {
                let end = place.left + place.width;
                let right = next.map_or(width, |next| f32::midpoint(end, next.left));
                let head = spoken.table.columns.get(place.column);
                let title = head.map_or("", |column| column.head.title);
                let sort = match self
                    .sorting()
                    .filter(|sorted| sorted.column == place.column)
                {
                    Some(Sorted { descends: true, .. }) => Sort::Descending,
                    Some(Sorted { .. }) => Sort::Ascending,
                    None => Sort::None,
                };
                let column = Column {
                    sort,
                    ..Column::new(title, right - left)
                };
                left = right;
                column
            })
            .collect()
    }

    /// Lays the widgets out as `view` asks, and draws them by the [`draw`] module.
    fn draw(&mut self, view: &View, lengths: &Lengths, measure: &dyn Measure) -> Vec<Command> {
        let table = self.table.take().unwrap_or_else(|| self.table());
        self.measured.get_mut().begin(lengths, measure);
        let mut ui = std::mem::take(&mut self.ui);
        let pen = Pen {
            lengths,
            measure,
            measured: &self.measured,
        };
        let places = draw::places(&table, view.width, pen);
        let spoken = Spoken {
            table: &table,
            places: &places,
        };
        let ring = lengths.length(LengthToken::FocusWidth);
        // The widgets keep room for a focus ring around them, which here is inside each.
        let area = Area {
            width: view.width + 2.0 * ring,
            height: view.height,
            focused: view.focused && self.keyboard,
        };
        let tree = self.tree(&spoken, view, lengths);
        let widgets = widget_lengths(lengths, draw::line(pen));
        let lay_out = |ui: &mut Ui| {
            let mut root = ui.view(&tree, area, &widgets, measure).semantic?;
            draw::shift(&mut root, -ring);
            Some(root)
        };
        let mut root = lay_out(&mut ui);
        if let Some(wheel) = root.as_ref().and_then(|root| self.hold(root, &table)) {
            let _scrolled = ui.input(&tree, &moved(&wheel, ring), &widgets, measure);
            root = lay_out(&mut ui);
        }
        self.held.clear();
        drop(tree);
        let mut commands = Vec::new();
        if let Some(mut root) = root {
            spoken.say(&mut root);
            commands = self.draw_all(&root, &spoken, view, pen);
            self.last_view = Some((*view, root));
        }
        self.measured.get_mut().end();
        self.ui = ui;
        self.table = Some(table);
        commands
    }

    /// Forgets the table, since what it shows changed. If the user has scrolled it, the next View keeps
    /// the rows they look at in place.
    fn renew(&mut self) {
        // After a second change before a View, the rows on show are still those of the first.
        let Some(table) = self.table.take() else {
            return;
        };
        let last = self.last_view.as_ref();
        let node = last.and_then(|(_, root)| find(root, Role::Table));
        let Some((heading, rows)) = node.and_then(|node| node.children.split_first()) else {
            return;
        };
        let top = heading.rect.y + heading.rect.height;
        // Half a pixel is less than any scroll and more than adding up rounds away.
        let is_at_top = table
            .lines
            .first()
            .zip(rows.first())
            .is_some_and(|(line, row)| line.key.0 == row.id && top - row.rect.y < 0.5);
        if !is_at_top {
            self.held = rows.iter().map(|row| (Key(row.id), row.rect.y)).collect();
        }
    }

    /// The turn of the wheel that puts the held rows of `table` back where they were, if they are
    /// elsewhere in `root`. A `Ui` can't be told how far a table is scrolled.
    fn hold(&self, root: &semantic::Node, table: &Table) -> Option<InputEvent> {
        let node = find(root, Role::Table)?;
        let row = node.children.get(1)?;
        // How far down the rows a row is, where the first of them is at 0.
        let depth = |key: Key| {
            let index = table.lines.iter().position(|line| line.key == key)?;
            let above = table.lines.iter().take(index);
            Some(above.map(|_| row.rect.height).sum::<f32>())
        };
        let first = row.rect.y - depth(Key(row.id))?;
        let mut held = self.held.iter();
        let (was, is) = held.find_map(|&(key, y)| Some((y, first + depth(key)?)))?;
        Some(InputEvent::Wheel(WheelEvent {
            point: Point::new(node.rect.x, node.rect.y),
            delta: WheelDelta::Pixels {
                x: 0.0,
                y: was - is,
            },
            modifiers: Modifiers::NONE,
        }))
    }

    fn draw_all(
        &self,
        root: &semantic::Node,
        spoken: &Spoken<'_>,
        view: &View,
        pen: Pen<'_>,
    ) -> Vec<Command> {
        let lit = self.lit(root);
        let mut commands = Vec::new();
        if let Some(tabs) = find(root, Role::RadioGroup) {
            for (node, label) in tabs.children.iter().zip(self.labels()) {
                let label = TabLabel {
                    is_ringed: tabs.states.focused && label.is_chosen,
                    ..label
                };
                let is_lit = lit == Some(Key(node.id));
                commands.extend(draw::tab(node.rect, label, is_lit, pen));
            }
        }
        if let Some(note) = self.note(spoken) {
            let top = heading_height(pen.lengths);
            let place = Rect {
                x: 0.0,
                y: top,
                width: view.width,
                height: (view.height - top).max(0.0),
            };
            commands.push(draw::note(note, place, pen));
        } else if let Some(node) = find(root, Role::Table) {
            let marked = self.marked(spoken.table);
            let marked = marked.and_then(|index| spoken.table.lines.get(index));
            let around = Around {
                places: spoken.places,
                sorted: self.sorting(),
                marked: marked.map(|line| line.key),
                lit,
                height: view.height,
            };
            commands.extend(draw::table(node, spoken.table, around, pen));
        }
        commands
    }

    /// The tab, the heading or the row under the pointer, where `root` are the last View's widgets.
    fn lit(&self, root: &semantic::Node) -> Option<Key> {
        let point = self.pointer?;
        let table = find(root, Role::Table);
        let under = |role: Role| draw::at(root, role, point).map(Key);
        // A row that is partly scrolled away also lies under the headings and the tabs.
        if table.is_some_and(|table| point.y >= table.rect.y) {
            under(Role::ColumnHeader).or_else(|| under(Role::Row))
        } else {
            under(Role::Radio)
        }
    }

    fn lit_now(&self) -> Option<Key> {
        let (_, root) = self.last_view.as_ref()?;
        self.lit(root)
    }

    /// How the chosen tab's table is sorted.
    fn sorting(&self) -> Option<Sorted> {
        self.sorted.get(self.tab as usize).copied().flatten()
    }

    /// Notes where the pointer is and whether the user is on the keyboard.
    fn notice(&mut self, event: &panel::Event) {
        match event {
            // The release of a key that closed something else isn't the user's move to the keyboard.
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
    }

    /// Forgets the table and which rows to hold, since the user asked for another one.
    fn show_anew(&mut self) {
        self.table = None;
        self.held.clear();
    }

    /// Does what the widgets ask for, where the columns `places` were on show.
    fn act(&mut self, message: Message, places: &[Place]) {
        match message {
            Message::ChooseTab(index) => {
                self.tab = Tab::ALL.get(index).copied().unwrap_or_default();
                self.show_anew();
            }
            Message::Sort(index) => {
                let sorted = self.sorted.get_mut(self.tab as usize);
                if let Some((place, sorted)) = places.get(index).zip(sorted) {
                    *sorted = next_sort(*sorted, place.column);
                }
                self.show_anew();
            }
            Message::Mark(index) => {
                let lines = self.table.as_ref().map(|table| &table.lines);
                let line = lines.and_then(|lines| lines.get(index));
                self.mark = line.map(|line| line.key);
            }
        }
    }
}

/// How a table is sorted once its heading `column` is pressed: from the least, then from the
/// greatest, then in its own order again.
fn next_sort(sorted: Option<Sorted>, column: usize) -> Option<Sorted> {
    match sorted.filter(|sorted| sorted.column == column) {
        None => Some(Sorted {
            column,
            descends: false,
        }),
        Some(Sorted {
            descends: false, ..
        }) => Some(Sorted {
            column,
            descends: true,
        }),
        Some(Sorted { descends: true, .. }) => None,
    }
}

/// The height of the row with the tabs: a tab is a little lower than a control.
fn heading_height(lengths: &Lengths) -> f32 {
    lengths.length(LengthToken::ControlHeight) + lengths.length(LengthToken::SmallSpace)
}

/// The height of the row with the columns' titles.
fn titles_height(lengths: &Lengths) -> f32 {
    lengths.length(LengthToken::ControlHeight) - lengths.length(LengthToken::SmallSpace)
}

/// The height of a table's row: a little more than a control, as in the watchlist.
fn row_height(lengths: &Lengths) -> f32 {
    let more = lengths.length(LengthToken::SmallSpace) / 2.0;
    (lengths.length(LengthToken::ControlHeight) + more).max(1.0)
}

/// How many whole rows fit in a panel `height` high, at least one.
fn rows_that_fit(height: f32, lengths: &Lengths) -> usize {
    let row = row_height(lengths);
    let mut bottom = heading_height(lengths) + titles_height(lengths) + row;
    for fit in 1..MOST_ROWS {
        bottom += row;
        if bottom > height {
            return fit;
        }
    }
    MOST_ROWS
}

/// `lengths` for the widgets, which take their sizes from tokens, so that they are where the panel
/// draws. `line` is the height of a line of their text.
fn widget_lengths(lengths: &Lengths, line: f32) -> Lengths {
    let medium = lengths.length(LengthToken::MediumSpace);
    let gap = lengths.length(LengthToken::SmallSpace) / 2.0;
    let mut widgets = lengths.clone();
    // The tabs.
    widgets.set_length(LengthToken::ControlHeight, heading_height(lengths));
    // Beside a tab's name, with half of the space between two tabs.
    widgets.set_length(LengthToken::MediumSpace, 1.25 * medium + gap / 2.0);
    // Before the first tab.
    widgets.set_length(LengthToken::LargeSpace, medium - gap / 2.0);
    // Above and below the columns' titles.
    let above = ((titles_height(lengths) - line) / 2.0).max(0.0);
    widgets.set_length(LengthToken::SmallSpace, above);
    widgets.set_length(ROW_HEIGHT, row_height(lengths));
    widgets
}

/// `event` as the widgets get it, whose place starts `by` pixels left of and above the panel's.
fn moved(event: &InputEvent, by: f32) -> InputEvent {
    let mut event = event.clone();
    let point = match &mut event {
        InputEvent::Pointer(pointer) => &mut pointer.point,
        InputEvent::Wheel(wheel) => &mut wheel.point,
        InputEvent::Touch(touch) => &mut touch.point,
        InputEvent::Key(_) => return event,
    };
    point.x += by;
    point.y += by;
    event
}

impl Node for Positions {
    fn inputs(&self) -> Vec<Schema> {
        books::inputs()
    }

    /// None of them is needed, so moving the panel to another account empties it at once and doesn't
    /// leave the last one's rows until the new broker has filled them all.
    fn input_is_optional(&self, _port: usize) -> bool {
        true
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let start = context.starting_over().then(|| context.now());
        let was_ready = self.is_ready();
        let keeps_table = match self.books.read(inputs, start) {
            Changed::Nothing => true,
            // With its many rows it isn't made again with every trade.
            Changed::Standing => self.tab == Tab::History,
            Changed::History => false,
        };
        if !keeps_table || self.is_ready() != was_ready {
            self.renew();
        }
        Ok(Vec::new())
    }
}

impl Panel for Positions {
    fn app_data(&mut self, data: &AppData) -> Result<(), String> {
        let (broker, result) = match market::read(data) {
            Ok(None) => return Ok(()),
            Ok(Some(broker)) => (broker, Ok(())),
            // It may name another account than the one whose rows are here.
            Err(error) => (Broker::Unreadable, Err(error)),
        };
        self.broker = broker;
        self.renew();
        result
    }

    fn view(
        &mut self,
        view: &View,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Viewed, String> {
        Ok(Viewed {
            commands: self.draw(view, lengths, measure),
            title: "Positions".into(),
            ..Viewed::default()
        })
    }

    fn input(
        &mut self,
        event: &panel::Event,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Handled, String> {
        let Some((view, _)) = self.last_view else {
            return Ok(Handled::default());
        };
        let lit = self.lit_now();
        self.notice(event);
        // The panel has no field, so no text is for it.
        let panel::Event::Input(input) = event else {
            return Ok(Handled::default());
        };
        let table = self.table.take().unwrap_or_else(|| self.table());
        let mut ui = std::mem::take(&mut self.ui);
        let pen = Pen {
            lengths,
            measure,
            measured: &self.measured,
        };
        let places = draw::places(&table, view.width, pen);
        let spoken = Spoken {
            table: &table,
            places: &places,
        };
        let tree = self.tree(&spoken, &view, lengths);
        let widgets = widget_lengths(lengths, draw::line(pen));
        let input = moved(input, lengths.length(LengthToken::FocusWidth));
        let response = ui.input(&tree, &input, &widgets, measure);
        drop(tree);
        self.ui = ui;
        self.table = Some(table);
        let mut redraw = response.redraw || !response.messages.is_empty();
        for message in response.messages {
            self.act(message, &places);
        }
        let lit_now = self.lit_now();
        redraw |= lit_now != lit;
        let lines = self.table.iter().flat_map(|table| &table.lines);
        let is_on_row = lines.into_iter().any(|line| Some(line.key) == lit_now);
        Ok(Handled {
            used: response.used,
            redraw,
            wake: false,
            // A press on a row opens nothing.
            cursor: match response.cursor {
                achart_ui::Cursor::Hand if !is_on_row => Cursor::Hand,
                achart_ui::Cursor::Hand
                | achart_ui::Cursor::Arrow
                | achart_ui::Cursor::Text
                | achart_ui::Cursor::ResizeLeftRight => Cursor::Arrow,
            },
        })
    }
}

/// Builds the panel, which has no settings.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's panel functions return a Result"
)]
fn positions(_settings: &Settings) -> Result<Positions, String> {
    Ok(Positions::new())
}

achart_sdk::panel_plugin!(
    positions,
    id = "panel.positions",
    name = "Positions",
    permissions = []
);

#[cfg(test)]
mod tests;
