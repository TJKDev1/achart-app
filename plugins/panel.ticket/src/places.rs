//! Where the parts of the ticket stand.
//!
//! The rows of the order hang from the top, and the sums and the button stand at the foot, so choosing
//! something or getting a note moves neither a field nor the button. In a panel too low for all that
//! can come, the button still stays, and the rows move closer once what shows has no room. All of it is
//! in the theme's lengths.

use achart_sdk::draw::Rect;
use achart_sdk::draw::theme::{LengthToken, Lengths};

use crate::Field;

/// How high a line of the small text is, in sizes of that text.
const LINE: f32 = 1.4;
/// The width of the names beside the fields and of the space after them, in times of `space.medium`.
const NAMES: f32 = 9.0;

/// What decides where the parts stand.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) is_sale: bool,
    /// Whether exits can be chosen.
    pub(crate) has_exits: bool,
    /// How many exits an order may carry here.
    pub(crate) most_exits: usize,
    /// Whether this one carries a stop, and whether a target.
    pub(crate) exits: [bool; 2],
    /// How many lines the note has, 0 without one.
    pub(crate) note_lines: u8,
    pub(crate) has_button: bool,
}

/// A field with its name and what stands under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) field: Field,
    pub(crate) name: Rect,
    pub(crate) place: Rect,
    pub(crate) caption: Rect,
}

/// Where the parts stand.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Places {
    /// The first row, but for the corner in which the shell has its ×.
    pub(crate) heading: Rect,
    pub(crate) side: Rect,
    pub(crate) kind: Rect,
    pub(crate) rows: Vec<Row>,
    /// The row with the name of the choice of exits, and the choice in it.
    pub(crate) exit: Option<[Rect; 2]>,
    /// The line that says what a sale changes.
    pub(crate) changes: Rect,
    /// The lines of the sums from the top, or none where they have no room.
    pub(crate) sums: Vec<Rect>,
    pub(crate) note: Rect,
    pub(crate) button: Option<Rect>,
}

/// The theme's lengths that the parts are made of.
#[derive(Clone, Copy, Debug)]
struct Sizes {
    control: f32,
    small: f32,
    medium: f32,
    /// A line of the sums, and the space between two.
    line: f32,
    between: f32,
}

impl Sizes {
    fn of(lengths: &Lengths) -> Self {
        let small = lengths.length(LengthToken::SmallSpace);
        Self {
            control: lengths.length(LengthToken::ControlHeight),
            small,
            medium: lengths.length(LengthToken::MediumSpace),
            line: LINE * lengths.length(LengthToken::TextSm),
            between: small / 2.0,
        }
    }

    fn margin(self) -> f32 {
        1.5 * self.medium
    }

    /// How high what stands under a field is.
    fn caption(self) -> f32 {
        2.0 * self.medium
    }

    /// How high a field is with what stands under it.
    fn row(self) -> f32 {
        self.control + self.small / 4.0 + self.caption()
    }

    fn button(self) -> f32 {
        self.control + 1.5 * self.small
    }

    /// How high a note with so many `lines` is.
    fn note(self, lines: u8) -> f32 {
        let least = self.control + self.small;
        (f32::from(lines) * self.line + 2.0 * self.small).max(least)
    }

    /// The width of the names beside the fields, with the space after them.
    fn names(self) -> f32 {
        NAMES * self.medium
    }

    /// The first row, for parts so wide.
    fn heading(self, width: f32) -> Rect {
        Rect {
            x: self.margin(),
            y: self.small,
            width: (width + self.margin() - self.control - 2.0 * self.small).max(0.0),
            height: self.control,
        }
    }

    /// Where the first part under the heading starts.
    fn top(self) -> f32 {
        self.control + 3.0 * self.small
    }

    /// The height of the rows with the spaces between them, for as many exits as an order may carry,
    /// whether this one does or not, and for a sale too, so that a choice doesn't move the button.
    fn most_rows(self, most_exits: usize) -> f32 {
        let fields = 2.0 * self.control + 2.0 * self.row();
        let (rows, gaps) = match most_exits {
            // A sale has its line there, and one more of its sums.
            0 => (fields + self.caption() + self.line + self.between, 4.0),
            1 => (fields + self.control + self.row(), 5.0),
            _ => (fields + self.control + 2.0 * self.row(), 6.0),
        };
        rows + gaps * self.medium
    }

    /// The height of the rows that show, without the spaces under them, and how many of these there
    /// are.
    fn rows(self, shape: Shape) -> (f32, f32) {
        let fields = 2.0 * self.control + 2.0 * self.row();
        if shape.is_sale {
            return (fields + self.caption(), 5.0);
        }
        let mut all = (fields, 4.0);
        if shape.has_exits {
            all = (all.0 + self.control, all.1 + 1.0);
        }
        for _ in shape.exits.iter().filter(|is_on| **is_on) {
            all = (all.0 + self.row(), all.1 + 1.0);
        }
        all
    }

    /// The space under each row if they reach down to `end`, no more than the theme's and never none.
    /// `None` if they have no room even with the least.
    fn gap(self, shape: Shape, end: f32) -> Option<f32> {
        let (rows, gaps) = self.rows(shape);
        let gap = (end - self.top() - rows) / gaps;
        (gap >= self.least_gap()).then_some(gap.min(self.medium))
    }

    /// The space between two rows in a panel that is too low.
    fn least_gap(self) -> f32 {
        self.small / 2.0
    }

    /// The height from the last row to the panel's foot, with two sums, a note of two lines and the
    /// button.
    fn foot(self) -> f32 {
        let sums = 2.0 * self.line + self.between;
        // Above and below the rule, and around the note.
        4.0 * self.medium + sums + self.note(2) + self.button() + self.margin()
    }
}

/// Puts the parts from the top down.
struct Column {
    y: f32,
    gap: f32,
    x: f32,
    width: f32,
}

impl Column {
    fn next(&mut self, height: f32) -> Rect {
        let place = Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height,
        };
        self.y += height + self.gap;
        place
    }

    /// The next place, for `field` with its name and what stands under it.
    fn row(&mut self, field: Field, sizes: Sizes) -> Row {
        let [name, place] = beside_name(self.next(sizes.row()), sizes.names());
        let height = sizes.control;
        Row {
            field,
            name: Rect { height, ..name },
            place: Rect { height, ..place },
            caption: Rect {
                y: place.y + place.height - sizes.caption(),
                height: sizes.caption(),
                ..place
            },
        }
    }
}

/// `row`, whose left has a name, and what is right of so wide a name.
fn beside_name(row: Rect, name: f32) -> [Rect; 2] {
    let right = Rect {
        x: row.x + name,
        width: (row.width - name).max(0.0),
        ..row
    };
    [row, right]
}

impl Places {
    /// The row of `field`, if it is there.
    pub(crate) fn row(&self, field: Field) -> Option<&Row> {
        self.rows.iter().find(|row| row.field == field)
    }

    pub(crate) fn of(shape: Shape, lengths: &Lengths) -> Self {
        let sizes = Sizes::of(lengths);
        let most = sizes.top() + sizes.most_rows(shape.most_exits) + sizes.foot();
        let bottom = shape.height.min(most);
        let (note, button) = foot(shape, sizes, bottom);
        let above = if shape.note_lines > 0 {
            note.y - sizes.medium
        } else {
            // Without a note its space above the button stays.
            button.map_or(bottom, |button| button.y) - 2.0 * sizes.medium
        };
        let mut sums = sums(shape, sizes, above);
        let rule = sums.first().map_or(above, |first| first.y - sizes.medium);
        let gap = sizes.gap(shape, rule).unwrap_or_else(|| {
            // The rows need the room of the sums.
            sums.clear();
            let gap = sizes.gap(shape, above);
            gap.unwrap_or(sizes.least_gap())
        });
        let width = (shape.width - 2.0 * sizes.margin()).max(0.0);
        let mut column = Column {
            y: sizes.top(),
            gap,
            x: sizes.margin(),
            width,
        };
        let side = column.next(sizes.control);
        let kind = column.next(sizes.control);
        let mut rows = vec![
            column.row(Field::Price, sizes),
            column.row(Field::Amount, sizes),
        ];
        let changes = Rect {
            height: sizes.caption(),
            y: column.y,
            x: sizes.margin(),
            width,
        };
        let exit = shape
            .has_exits
            .then(|| beside_name(column.next(sizes.control), sizes.names()));
        if !shape.is_sale {
            let fields = [Field::Stop, Field::Target].into_iter().zip(shape.exits);
            let fields = fields.filter(|(_, is_on)| *is_on);
            rows.extend(fields.map(|(field, _)| column.row(field, sizes)));
        }
        Self {
            heading: sizes.heading(width),
            side,
            kind,
            rows,
            exit,
            changes,
            sums,
            note,
            button,
        }
    }
}

/// The note, and the button if there is one. Without it the note takes its place.
fn foot(shape: Shape, sizes: Sizes, bottom: f32) -> (Rect, Option<Rect>) {
    let foot = |bottom: f32, height: f32| Rect {
        x: sizes.margin(),
        y: bottom - height,
        width: (shape.width - 2.0 * sizes.margin()).max(0.0),
        height,
    };
    let button = foot(bottom - sizes.margin(), sizes.button());
    let button = shape.has_button.then_some(button);
    let under = match button {
        Some(button) => button.y - sizes.medium,
        None => bottom - sizes.margin(),
    };
    (foot(under, sizes.note(shape.note_lines)), button)
}

/// The lines of the sums, down to `above`.
fn sums(shape: Shape, sizes: Sizes, above: f32) -> Vec<Rect> {
    let count = if shape.is_sale { 3 } else { 2 };
    let mut y = above + sizes.between;
    let mut lines = Vec::new();
    for _ in 0..count {
        y -= sizes.line + sizes.between;
        lines.push(Rect {
            x: sizes.margin(),
            y,
            width: (shape.width - 2.0 * sizes.margin()).max(0.0),
            height: sizes.line,
        });
    }
    lines.reverse();
    lines
}

/// The places of `count` options that share `place` alike, and the space around them is `padding`.
pub(crate) fn options(place: Rect, count: u8, padding: f32) -> Vec<Rect> {
    let width = (place.width - padding) / f32::from(count.max(1));
    (0..count)
        .map(|index| Rect {
            x: place.x + padding + f32::from(index) * width,
            y: place.y + padding,
            width: (width - padding).max(0.0),
            height: (place.height - 2.0 * padding).max(0.0),
        })
        .collect()
}
