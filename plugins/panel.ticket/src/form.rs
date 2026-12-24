//! The form: its widgets, and one View of it.

use std::borrow::Cow;

use achart_plugin_account_view::pen::{Pen, inset};
use achart_sdk::draw::semantic::Node;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};
use achart_sdk::draw::{Command, Point, Rect};
use achart_sdk::panel::{TextArea, View, Viewed};
use achart_ui::{
    Area, Axis, FieldLook as WidgetLook, Frame, Gap, Grid, Handler, Key, RowHeight, Stack,
    TextField, Track, Widget,
};

use crate::account::Press;
use crate::draw::{self, Access, ButtonLook, Choice, Does, FieldLook, Over};
use crate::order::Order;
use crate::parts::{Part, Parts};
use crate::places::{Places, Row, Shape, options};
use crate::ticket::{
    EXIT, EXIT_NAMES, HAS_STOP, HAS_TARGET, KIND, KIND_NAMES, Message, NEW_ORDER, Now, SEND, SIDE,
    SIDE_NAMES, Seen, Shown, Ticket, UNIT, key_of, name_of,
};
use crate::words::{ButtonWords, Words, nothing_free, units};
use crate::{Field, Side};

/// The length the widgets take the width of a price's text from. No theme's value of it reaches them.
const PRICE_WIDTH: LengthToken = LengthToken::PaletteRowHeight;
/// The same for the size, beside which the units stand.
const SIZE_WIDTH: LengthToken = LengthToken::LargeSpace;
/// The space beside a field's text, in times of `space.medium`.
const BESIDE: f32 = 0.75;

/// What a size has room for at least, beside units with long names.
const LEAST_SIZE: &str = "00000000";

/// What stands in an empty size.
const EMPTY_SIZE: &str = "0";

/// The size's field with the units in it.
struct SizeBox {
    /// Where its text can be.
    text: Rect,
    units: Vec<Rect>,
    /// Their names, as much of each as there is room for.
    names: Vec<String>,
}

impl SizeBox {
    /// The field `place` with units of these `names`.
    fn of(place: Rect, names: &[String], pen: Pen<'_>) -> Self {
        let thin = pen.length(LengthToken::ThinLineWidth);
        let height = draw::unit_height(pen);
        let names = short_names(place, names, pen);
        let mut right = place.x + place.width - 0.75 * pen.length(LengthToken::SmallSpace);
        let mut units = Vec::new();
        for name in names.iter().rev() {
            let width = draw::unit_width(name, pen);
            units.push(Rect {
                x: right - width,
                y: place.y + (place.height - height) / 2.0,
                width,
                height,
            });
            right -= width + thin;
        }
        units.reverse();
        let left = units.first().map_or(place.x + place.width, |unit| unit.x);
        Self {
            text: Rect {
                width: (left - place.x).max(0.0),
                ..place
            },
            units,
            names,
        }
    }
}

/// The `names` of the units in the field `place`, the longest cut short where a size wouldn't have its
/// room beside them. A number never gives way to a name.
fn short_names(place: Rect, names: &[String], pen: Pen<'_>) -> Vec<String> {
    let beside = 2.0 * BESIDE * pen.length(LengthToken::MediumSpace);
    let size = pen.advance(LEAST_SIZE, draw::BODY) + beside;
    let between = 3.0 * pen.length(LengthToken::ThinLineWidth);
    let room = place.width - size - between - 0.75 * pen.length(LengthToken::SmallSpace);
    let mut names = names.to_vec();
    for _ in 0..names.len() {
        let widths = names.iter().map(|name| draw::unit_width(name, pen));
        let widths: Vec<f32> = widths.collect();
        // Below 0 where all fit, and then each name stays whole.
        let excess = widths.iter().sum::<f32>() - room;
        let widest = widths.iter().copied().fold(0.0, f32::max);
        let at = widths.iter().position(|&width| width >= widest);
        if let Some(name) = at.and_then(|at| names.get_mut(at)) {
            *name = draw::short_unit(name, widest - excess, pen);
        }
    }
    names
}

/// What a View is drawn with.
struct Sheet<'a> {
    now: &'a Now,
    places: &'a Places,
    size: &'a SizeBox,
    /// What the widgets drew, of which only the fields' texts show.
    frame: &'a Frame,
    /// Their lengths.
    widgets: &'a Lengths,
    pen: Pen<'a>,
}

/// `widgets` in a column without spaces.
fn column(children: Vec<Widget<'static, Message>>) -> Widget<'static, Message> {
    Widget::Stack(Stack {
        axis: Axis::Column,
        gap: Gap::None,
        padding: Gap::None,
        children,
    })
}

/// A choice between options with these `names`, which takes no press unless `is_open`.
fn choice(
    (key, label): (Key, &'static str),
    names: Vec<Cow<'static, str>>,
    chosen: usize,
    is_open: bool,
    make: fn(usize) -> Message,
) -> Widget<'static, Message> {
    let mut widget = Widget::segmented(key, label, names, chosen, make);
    if let Widget::Segmented(choices) = &mut widget
        && !is_open
    {
        choices.on_select = None;
    }
    widget
}

fn cows(names: &[&'static str]) -> Vec<Cow<'static, str>> {
    names.iter().map(|&name| Cow::Borrowed(name)).collect()
}

impl Ticket {
    /// The widgets, one above the other, in the order of the Tab key. The texts between them are for a
    /// screen reader.
    pub(crate) fn tree(&self, now: &Now) -> Widget<'static, Message> {
        let is_open = now.gate.is_form_open;
        let side = self.draft.side as usize;
        let kind = self.draft.kind as usize;
        let mut children = vec![
            choice(
                (SIDE, "Side"),
                cows(&SIDE_NAMES),
                side,
                is_open,
                Message::ChooseSide,
            ),
            choice(
                (KIND, "Type"),
                cows(&KIND_NAMES),
                kind,
                is_open,
                Message::ChooseKind,
            ),
        ];
        self.add_field(Field::Price, now, &mut children);
        self.add_field(Field::Amount, now, &mut children);
        if let Some(market) = self.market() {
            let names = units(market).map(Cow::Owned).into();
            let unit = self.draft.unit as usize;
            children.push(choice(
                (UNIT, "Unit"),
                names,
                unit,
                is_open,
                Message::ChooseUnit,
            ));
        }
        if self.has_exits() {
            children.extend(self.exits(is_open));
        }
        for field in [Field::Stop, Field::Target] {
            if self.shows(field) {
                self.add_field(field, now, &mut children);
            }
        }
        children.extend(self.said(now).into_iter().map(Widget::text));
        if let Some(words) = self.button_words(now) {
            let key = button_key(now.gate.press);
            let message = if key == NEW_ORDER {
                Message::NewOrder
            } else {
                Message::Send
            };
            let mut button = Widget::button(key, words.line(), message);
            if let Widget::Button(button) = &mut button
                && !matches!(now.gate.press, Press::Open | Press::NewOrder)
            {
                button.on_press = None;
            }
            children.push(button);
        }
        column(children)
    }

    /// The choice of exits: one of them, or each by itself where an order carries both.
    fn exits(&self, is_open: bool) -> Vec<Widget<'static, Message>> {
        let exits = self.draft.exits;
        if !self.has_two_exits() {
            let chosen = match (exits.stop, exits.target) {
                (true, _) => 1,
                (false, true) => 2,
                (false, false) => 0,
            };
            let names = cows(&EXIT_NAMES);
            let make = Message::ChooseExit;
            return vec![choice((EXIT, "Exit"), names, chosen, is_open, make)];
        }
        let tick = |key, name: &'static str, is_on, make: fn(bool) -> Message| {
            let mut widget = Widget::checkbox(key, name, is_on, make);
            if let Widget::Checkbox(checkbox) = &mut widget
                && !is_open
            {
                checkbox.on_toggle = None;
            }
            widget
        };
        vec![
            tick(HAS_STOP, "Stop", exits.stop, Message::SetStop),
            tick(HAS_TARGET, "Target", exits.target, Message::SetTarget),
        ]
    }

    /// Adds `field`'s widget, and what stands under it, to `children`.
    fn add_field(&self, field: Field, now: &Now, children: &mut Vec<Widget<'static, Message>>) {
        let is_open = now.gate.is_form_open && self.takes_text(field);
        let text = if self.takes_text(field) {
            self.draft.texts.of(field).as_str().to_owned()
        } else {
            self.last_price(&now.sums)
        };
        let widget = Widget::TextField(TextField {
            key: key_of(field),
            text: text.into(),
            label: name_of(field).into(),
            placeholder: "".into(),
            look: WidgetLook::Box,
            on_change: is_open.then(|| Handler::new(move |text| Message::Edit(field, text))),
            on_submit: is_open.then_some(Message::Send),
        });
        let width = if field == Field::Amount {
            SIZE_WIDTH
        } else {
            PRICE_WIDTH
        };
        children.push(Widget::Grid(Grid {
            // Nothing stands beside it, to take the width that is left. The last column always does.
            columns: 2,
            widths: vec![Track::Length(width), Track::Fill],
            rows: RowHeight::Fit,
            gap: Gap::None,
            children: vec![widget, column(Vec::new())],
        }));
        let words = self.caption(field, now);
        children.extend(words.texts.into_iter().next().map(Widget::text));
    }

    /// What stands under `field`.
    fn caption(&self, field: Field, now: &Now) -> Words {
        let about = self.about(now);
        about.map_or_else(Words::nothing, |about| about.caption(field))
    }

    /// What the ticket says besides: what there is, what a sale changes, the sums and the note.
    fn said(&self, now: &Now) -> Vec<String> {
        let mut said = Vec::new();
        if let Some(about) = self.about(now) {
            said.extend(about.free().texts.into_iter().next());
            said.extend(self.changes(now).into_iter().next());
            let lines = about.lines().into_iter();
            said.extend(lines.map(|line| format!("{} {}", line.label, line.value)));
        }
        if let Some(note) = &now.gate.note {
            said.push(note.head.clone());
            said.push(note.more.clone());
        }
        said.retain(|text| !text.is_empty());
        said
    }

    /// What a sale does to the orders that rest.
    fn changes(&self, now: &Now) -> Vec<String> {
        let about = self.about(now).filter(|_| self.draft.side == Side::Sell);
        about.map_or_else(Vec::new, |about| about.changes())
    }

    /// The words on the button, or none while it isn't there.
    fn button_words(&self, now: &Now) -> Option<ButtonWords> {
        let is_live = self.account.as_ref().map(|account| account.is_live);
        match (now.gate.press, self.about(now), is_live) {
            (Press::NewOrder, ..) => Some(ButtonWords::new("New order")),
            (Press::Sending, ..) => Some(ButtonWords::new("Sending…")),
            (Press::Open | Press::Shut, Some(about), Some(is_live)) => Some(about.button(is_live)),
            (Press::Gone | Press::Open | Press::Shut, ..) => None,
        }
    }

    /// Lays the widgets out, and draws the form.
    pub(crate) fn draw(&mut self, view: &View, lengths: &Lengths, measure: &dyn Measure) -> Viewed {
        self.measured.get_mut().begin(lengths, measure);
        let mut ui = std::mem::take(&mut self.ui);
        let pen = Pen {
            lengths,
            measure,
            measured: &self.measured,
        };
        let now = self.now();
        let places = Places::of(self.shape(view, &now), lengths);
        let names = self.market().map(units);
        let size = places.row(Field::Amount).map(|row| row.place);
        let names = names.as_ref().map_or(&[][..], |names| &names[..]);
        let size = SizeBox::of(size.unwrap_or(places.side), names, pen);
        let widgets = widget_lengths(lengths, places.rows.first(), &size);
        let area = Area {
            width: view.width,
            height: view.height,
            focused: view.focused,
        };
        let tree = self.tree(&now);
        let frame = ui.view(&tree, area, &widgets, measure);
        drop(tree);
        let sheet = Sheet {
            now: &now,
            places: &places,
            size: &size,
            frame: &frame,
            widgets: &widgets,
            pen,
        };
        let mut parts = self.parts(&sheet);
        self.describe(&mut parts, &now);
        let commands = self.draw_all(&sheet, &parts);
        let text_area = frame.text_area.and_then(|area| {
            let field = parts.all.iter().find(|part| ui.focus() == Some(part.key));
            let by = field?.moved?;
            Some(TextArea {
                field: shifted(area.field, by),
                caret: shifted(area.caret, by),
            })
        });
        self.seen = Seen {
            form: Some(self.as_shown(&now)),
            parts,
            lengths: Some(widgets),
        };
        self.measured.get_mut().end();
        self.ui = ui;
        Viewed {
            commands,
            title: "Order".into(),
            text_area,
            ..Viewed::default()
        }
    }

    /// The form with the numbers of `now`, as a View shows it.
    fn as_shown(&self, now: &Now) -> Shown {
        // Of a button that says "Sending…" or is grey nothing goes, also if it is another one by then.
        let is_open = now.gate.press == Press::Open;
        Shown {
            draft: self.draft.clone(),
            sums: now.sums.clone(),
            last: now.last,
            order: Order::of(&self.draft, &now.sums).filter(|_| is_open),
        }
    }

    /// Says in the tree for a screen reader what the panel shows by its colours: that the button would
    /// send nothing, and what is wrong with a field.
    fn describe(&self, parts: &mut Parts, now: &Now) {
        if now.gate.press == Press::Open && !takes_order(now) {
            parts.change(SEND, |button| button.states.disabled = true);
        }
        let Some(about) = self.about(now).filter(|_| now.gate.is_form_open) else {
            return;
        };
        for field in Field::ALL {
            let why = about.caption(field).texts.into_iter().next();
            if let Some(why) = why.filter(|_| about.is_marked(field)) {
                let name = format!("{}: {why}", name_of(field));
                parts.change(key_of(field), |field| field.name = name);
            }
        }
    }

    fn shape(&self, view: &View, now: &Now) -> Shape {
        let exits = self.draft.exits;
        let note = now.gate.note.as_ref();
        Shape {
            width: view.width,
            height: view.height,
            is_sale: self.draft.side == Side::Sell,
            has_exits: self.has_exits(),
            most_exits: self.most_exits(),
            exits: [exits.stop, exits.target],
            note_lines: note.map_or(0, |note| if note.more.is_empty() { 1 } else { 2 }),
            has_button: now.gate.press != Press::Gone,
        }
    }

    /// The parts that take a press, where `sheet` has them.
    fn parts(&self, sheet: &Sheet<'_>) -> Parts {
        let mut parts = Parts {
            all: Vec::new(),
            root: sheet.frame.semantic.clone(),
        };
        let places = sheet.places;
        let padding = draw::choice_padding(sheet.pen);
        let mut add = |key: Key, places: &[Rect]| {
            let options = (0_u64..).zip(places);
            parts.all.extend(options.map(|(index, &place)| Part {
                key: key.child(index),
                place,
                moved: None,
            }));
        };
        add(SIDE, &options(places.side, 2, padding));
        add(KIND, &options(places.kind, 3, padding));
        add(UNIT, &sheet.size.units);
        if let Some([_, place]) = places.exit
            && !self.has_two_exits()
        {
            add(EXIT, &options(place, 3, padding));
        }
        let mut alone = Vec::new();
        if let Some([_, place]) = places.exit
            && self.has_two_exits()
        {
            // Each is chosen by itself, so their lines don't make one.
            let gap = if padding > 0.0 {
                0.0
            } else {
                sheet.pen.length(LengthToken::SmallSpace) / 2.0
            };
            let ticks = options(place, 2, padding).into_iter();
            let ticks = ticks.map(|tick| Rect {
                x: tick.x + if tick.x > place.x { gap } else { 0.0 },
                width: tick.width - gap,
                ..tick
            });
            alone.extend([HAS_STOP, HAS_TARGET].into_iter().zip(ticks));
        }
        let key = button_key(sheet.now.gate.press);
        alone.extend(places.button.map(|place| (key, place)));
        parts.all.extend(alone.into_iter().map(|(key, place)| Part {
            key,
            place,
            moved: None,
        }));
        for row in &places.rows {
            let key = key_of(row.field);
            let widget = parts.widget(key);
            let moved = widget.and_then(|widget| moved(row, widget, sheet));
            parts.all.push(Part {
                key,
                place: row.place,
                moved,
            });
        }
        parts
    }

    fn draw_all(&self, sheet: &Sheet<'_>, parts: &Parts) -> Vec<Command> {
        let (places, pen, now) = (sheet.places, sheet.pen, sheet.now);
        let is_open = now.gate.is_form_open;
        let about = self.about(now);
        let free = about.map_or_else(Words::nothing_free, |about| about.free());
        let mut commands = draw::heading(places.heading, &free, pen);
        let up_or_down = [ColorToken::UpText, ColorToken::DownText];
        let chosen = [ColorToken::SelectedOptionText; 3];
        let side = self.options(SIDE, &SIDE_NAMES, &up_or_down, (sheet, parts));
        commands.extend(draw::choice(places.side, &side, is_open, pen));
        let kind = self.options(KIND, &KIND_NAMES, &chosen, (sheet, parts));
        commands.extend(draw::choice(places.kind, &kind, is_open, pen));
        if let Some([name, place]) = places.exit {
            commands.push(draw::name("Exit", name, is_open, pen));
            let exits = if self.has_two_exits() {
                self.ticks((sheet, parts))
            } else {
                self.options(EXIT, &EXIT_NAMES, &chosen, (sheet, parts))
            };
            commands.extend(draw::choice(place, &exits, is_open, pen));
        }
        for row in &places.rows {
            commands.extend(self.draw_row(row, sheet, parts));
        }
        if self.market().is_some() {
            let names: Vec<&str> = sheet.size.names.iter().map(String::as_str).collect();
            let units = self.options(UNIT, &names, &[ColorToken::Text; 3], (sheet, parts));
            commands.extend(draw::units(&units, is_open, pen));
        }
        commands.extend(draw::changes(places.changes, &self.changes(now), pen));
        if let Some(about) = about {
            commands.extend(draw::sums(&places.sums, &about.lines(), pen));
        }
        if let Some(note) = &now.gate.note {
            commands.extend(draw::note(places.note, note, pen));
        }
        if let Some(place) = places.button {
            let words = self.button_words(now);
            let words = words.unwrap_or_else(|| ButtonWords::new(""));
            let look = self.button_look(sheet, parts);
            commands.extend(draw::button(place, &words, look, pen));
        }
        commands
    }

    fn button_look(&self, sheet: &Sheet<'_>, parts: &Parts) -> ButtonLook {
        // It takes a press while something is wrong too, and shows where that is.
        let is_open = takes_order(sheet.now);
        let is_live = self.account.as_ref().is_some_and(|account| account.is_live);
        let key = button_key(sheet.now.gate.press);
        let node = parts.widget(key);
        ButtonLook {
            does: match (is_open, is_live) {
                _ if key == NEW_ORDER => Does::StartsOver,
                (false, _) => Does::Nothing,
                (true, false) => Does::SendsOnPaper,
                (true, true) => Does::SendsLive,
            },
            over: if !self.is_lit(key, parts) {
                Over::Elsewhere
            } else if self.held == Some(key) {
                Over::Held
            } else {
                Over::Button
            },
            is_ringed: self.keyboard && node.is_some_and(|node| node.states.focused),
        }
    }

    /// Whether the pointer is over the part `key`.
    fn is_lit(&self, key: Key, parts: &Parts) -> bool {
        let under = self.pointer.and_then(|point| parts.at(point));
        under.is_some_and(|part| part.key == key)
    }

    /// The options of the choice `key`, each with the colour it has while it is chosen.
    fn options<'a>(
        &self,
        key: Key,
        names: &[&'a str],
        colors: &[ColorToken],
        (sheet, parts): (&Sheet<'_>, &Parts),
    ) -> Vec<Choice<'a>> {
        let Some(group) = parts.widget(key) else {
            return Vec::new();
        };
        let names = names.iter().zip(colors).zip(&group.children);
        let options = names.filter_map(|((&text, &color), node)| {
            let part = parts.all.iter().find(|part| part.key.0 == node.id)?;
            let is_chosen = node.states.selected;
            Some(Choice {
                text,
                place: part.place,
                chosen: is_chosen.then_some(color),
                is_lit: sheet.now.gate.is_form_open && self.is_lit(part.key, parts),
                is_ringed: is_chosen && self.keyboard && group.states.focused,
            })
        });
        options.collect()
    }

    /// The exits that are chosen each by itself.
    fn ticks(&self, (sheet, parts): (&Sheet<'_>, &Parts)) -> Vec<Choice<'static>> {
        let all = [HAS_STOP, HAS_TARGET].into_iter().zip(["Stop", "Target"]);
        let ticks = all.filter_map(|(key, text)| {
            let node: &Node = parts.widget(key)?;
            let part = parts.all.iter().find(|part| part.key == key)?;
            let is_on = node.states.checked == Some(true);
            Some(Choice {
                text,
                place: part.place,
                chosen: is_on.then_some(ColorToken::SelectedOptionText),
                is_lit: sheet.now.gate.is_form_open && self.is_lit(key, parts),
                is_ringed: self.keyboard && node.states.focused,
            })
        });
        ticks.collect()
    }

    /// A field with its name, its text and what stands under it.
    fn draw_row(&self, row: &Row, sheet: &Sheet<'_>, parts: &Parts) -> Vec<Command> {
        let (pen, now) = (sheet.pen, sheet.now);
        let is_form_open = now.gate.is_form_open;
        let key = key_of(row.field);
        let node = parts.widget(key);
        let is_marked = self
            .about(now)
            .is_some_and(|about| about.is_marked(row.field));
        let look = FieldLook {
            access: if !is_form_open {
                Access::Closed
            } else if self.takes_text(row.field) {
                Access::Open
            } else {
                Access::Fixed
            },
            is_marked,
            is_focused: node.is_some_and(|node| node.states.focused),
        };
        let mut commands = vec![draw::name(name_of(row.field), row.name, is_form_open, pen)];
        commands.extend(draw::field(row.place, look, pen));
        let place = sheet.text_place(row);
        let inside = inset(place, sheet.beside());
        let written = node.and_then(|node| field_text(&sheet.frame.commands, node.rect));
        let text = shown_text(written).map_or("", |(_, text)| text);
        if text.is_empty() && row.field == Field::Amount {
            commands.push(draw::in_field(
                EMPTY_SIZE,
                inside,
                ColorToken::TextFaint,
                pen,
            ));
        }
        if look.access == Access::Fixed {
            let text = self.last_price(&now.sums);
            commands.push(draw::in_field(&text, inside, ColorToken::TextMuted, pen));
        } else if !look.is_focused && !pen.fits(text, draw::BODY, inside.width) {
            let color = draw::or_faint(ColorToken::Text, is_form_open);
            commands.push(draw::in_field(text, inside, color, pen));
        } else if let Some(written) = written {
            let part = parts.all.iter().find(|part| part.key == key);
            let by = part.and_then(|part| part.moved);
            let shows = Rect {
                y: place.y,
                height: place.height,
                ..inset(place, sheet.beside() / 2.0)
            };
            commands.extend(by.map(|by| draw::moved(written.to_vec(), by, shows)));
        }
        let words = self.caption(row.field, now);
        commands.extend(draw::caption(row.caption, &words, is_form_open, pen));
        commands
    }
}

impl Sheet<'_> {
    /// The space on either side of a field's text.
    fn beside(&self) -> f32 {
        self.widgets.length(LengthToken::MediumSpace)
    }

    /// Where the text of `row` can be.
    fn text_place(&self, row: &Row) -> Rect {
        if row.field == Field::Amount {
            self.size.text
        } else {
            row.place
        }
    }
}

/// How far the text of `row` is from where the widgets have it, in `node`: its end stands at the
/// field's end. One longer than the field shows what stands around the caret, or its start.
///
/// A field of the library's starts at its left (TJKDev1/achartengine#1126), and is wider than the
/// size's.
fn moved(row: &Row, node: &Node, sheet: &Sheet<'_>) -> Option<Point> {
    let widget = node.rect;
    let place = sheet.text_place(row);
    let inside = inset(place, sheet.beside());
    let down = place.y - widget.y;
    // An empty field has a text too, which is empty.
    let (origin, text) = shown_text(field_text(&sheet.frame.commands, widget))?;
    let spare = inside.width - sheet.pen.advance(text, draw::BODY);
    let caret = sheet.frame.text_area.map(|area| area.caret.x);
    let caret = caret.filter(|_| node.states.focused);
    // The widget scrolls so that its own width shows the caret, and this may be narrower.
    let shown = caret.map_or(0.0, |caret| caret - widget.x - sheet.beside());
    let scrolled = caret.map_or(0.0, |caret| caret - origin.x) - shown.min(inside.width);
    // Never further than to the text's end, which for a short one stands right of the start.
    let start = inside.x - scrolled.min(-spare);
    Some(Point::new(start - origin.x, down))
}

impl Words {
    fn nothing() -> Self {
        Self {
            texts: Vec::new(),
            ink: crate::words::Ink::Muted,
        }
    }

    fn nothing_free() -> Self {
        Self {
            texts: vec![nothing_free()],
            ..Self::nothing()
        }
    }
}

/// Whether a press on the button sends the order.
fn takes_order(now: &Now) -> bool {
    now.gate.press == Press::Open && now.sums.stops_at().is_none()
}

/// The key of the button that `press` is on.
fn button_key(press: Press) -> Key {
    if press == Press::NewOrder {
        NEW_ORDER
    } else {
        SEND
    }
}

/// `lengths` for the widgets, which take their sizes from tokens, so that a field is as wide as `row`
/// has it, and the size's as wide as the units leave it.
fn widget_lengths(lengths: &Lengths, row: Option<&Row>, size: &SizeBox) -> Lengths {
    let mut widgets = lengths.clone();
    let width = row.map_or(0.0, |row| row.place.width);
    widgets.set_length(PRICE_WIDTH, width);
    widgets.set_length(SIZE_WIDTH, size.text.width);
    let beside = BESIDE * lengths.length(LengthToken::MediumSpace);
    widgets.set_length(LengthToken::MediumSpace, beside);
    widgets
}

/// What the widgets drew in the field `widget`: its text, the selection and the caret. They stand one
/// above the other, and only a field clips what is in it.
fn field_text(commands: &[Command], widget: Rect) -> Option<&[Command]> {
    commands.iter().find_map(|command| {
        let Command::Clip { rect, commands, .. } = command else {
            return None;
        };
        (rect.y >= widget.y).then_some(commands.as_slice())
    })
}

/// The text among what the widgets drew in a field, and where it starts. A selection splits it into
/// parts of a clip each, which all have the whole text.
fn shown_text(commands: Option<&[Command]>) -> Option<(Point, &str)> {
    commands?.iter().find_map(|command| {
        if let Command::Text {
            origin, content, ..
        } = command
        {
            Some((*origin, content.as_str()))
        } else if let Command::Clip { commands, .. } = command {
            shown_text(Some(commands))
        } else {
            None
        }
    })
}

fn shifted(rect: Rect, by: Point) -> Rect {
    Rect {
        x: rect.x + by.x,
        y: rect.y + by.y,
        ..rect
    }
}
