//! How the parts of the ticket look, in the places the [`places`](crate::places) module gives them.
//!
//! `achart-ui` takes the input and keeps the caret, the selection and the text's undo. The panel draws
//! the rest itself, since the library's controls can't look like the design: their options aren't as
//! wide as the row, and a field's text starts at its left (TJKDev1/achartengine#1126).

use achart_plugin_account_view::pen::{
    Pen, Style, chosen_ground, fill, fill_round, focus_ring, foot, inset, outline,
};
use achart_sdk::draw::text::Run;
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, DashPattern, Font, Length, Point, Rect, Stroke, Weight, shadow};

use crate::account::{Edge, Note};
use crate::words::{ButtonWords, Ink, Line, Words};

/// A field's text and the name beside it.
pub(crate) const BODY: Style = Style {
    size: LengthToken::TextMd,
    weight: WeightToken::Text,
};
/// The chosen one of some options.
const CHOSEN: Style = Style {
    size: LengthToken::TextMd,
    weight: WeightToken::Selected,
};
/// The button.
const BUTTON: Style = Style {
    size: LengthToken::TextMd,
    weight: WeightToken::Strong,
};
/// The sums, a note and the heading.
const SMALL: Style = Style {
    size: LengthToken::TextSm,
    weight: WeightToken::Text,
};
/// The one of them that counts.
const STRONG: Style = Style {
    size: LengthToken::TextSm,
    weight: WeightToken::Strong,
};
/// What stands under a field, and the units in it.
const TINY: Style = Style {
    size: LengthToken::TextXs,
    weight: WeightToken::Text,
};
/// What is wrong with a field, and the chosen unit.
const TINY_STRONG: Style = Style {
    size: LengthToken::TextXs,
    weight: WeightToken::Strong,
};

fn color(ink: Ink) -> ColorToken {
    match ink {
        Ink::Text => ColorToken::Text,
        Ink::Muted => ColorToken::TextMuted,
        Ink::Up => ColorToken::UpText,
        Ink::Down => ColorToken::DownText,
        Ink::Warning => ColorToken::Warning,
        Ink::Danger => ColorToken::Danger,
    }
}

/// `token`, or the faint one in a form that is closed. That is for what the order is.
pub(crate) fn or_faint(token: ColorToken, is_open: bool) -> ColorToken {
    if is_open {
        token
    } else {
        ColorToken::TextFaint
    }
}

/// `token`, or in a form that is closed a colour that is fainter still, for all that only says what
/// could be changed there. No text colour is that faint, and the edge of a control is.
fn or_faded(token: ColorToken, is_open: bool) -> ColorToken {
    if is_open { token } else { ColorToken::Border }
}

/// How often the see-through colour of a gain or a loss covers itself in a closed form, where it is a
/// quarter of the full one in most themes. That comes to a little over half.
const PALE: usize = 3;

/// What an option is written in, one over the other: `color`, or a pale one in a form that is closed.
/// The side stays green or red there, so that nobody takes one order for the other, and what isn't
/// chosen is the palest.
fn inks(color: ColorToken, is_open: bool) -> Vec<ColorToken> {
    if is_open {
        vec![color]
    } else if color == ColorToken::TextMuted {
        vec![or_faded(color, is_open)]
    } else if color == ColorToken::UpText {
        vec![ColorToken::UpFill; PALE]
    } else if color == ColorToken::DownText {
        vec![ColorToken::DownFill; PALE]
    } else {
        vec![ColorToken::TextFaint]
    }
}

/// The first of `texts` that fits in `width`.
fn first_that_fits<'a>(
    texts: &'a [String],
    style: Style,
    width: f32,
    pen: Pen<'_>,
) -> Option<&'a str> {
    let text = texts.iter().find(|text| pen.fits(text, style, width));
    text.map(String::as_str)
}

/// `text` as it is, or cut short after a whole word of it, so that no number loses its end.
fn cut_between_words(text: &str, style: Style, width: f32, pen: Pen<'_>) -> String {
    if pen.fits(text, style, width) {
        return text.to_owned();
    }
    let mut left = text;
    while let Some((before, _)) = left.rsplit_once(' ') {
        left = before;
        let cut = format!("{left}…");
        if pen.fits(&cut, style, width) {
            return cut;
        }
    }
    String::new()
}

/// The panel's name, and what there is for the order.
pub(crate) fn heading(place: Rect, free: &Words, pen: Pen<'_>) -> Vec<Command> {
    let name = "Order";
    let mut commands = vec![pen.write(name, place.x, place, (STRONG, ColorToken::Text))];
    let used = pen.advance(name, STRONG) + pen.length(LengthToken::MediumSpace);
    if let Some(text) = first_that_fits(&free.texts, SMALL, place.width - used, pen) {
        commands.push(pen.write_right(text, place, (SMALL, color(free.ink))));
    }
    commands
}

/// The name of a field or a choice.
pub(crate) fn name(text: &str, place: Rect, is_open: bool, pen: Pen<'_>) -> Command {
    let color = or_faded(ColorToken::TextMuted, is_open);
    pen.write(text, place.x, place, (BODY, color))
}

/// One of the options of a choice.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Choice<'a> {
    pub(crate) text: &'a str,
    pub(crate) place: Rect,
    /// Its colour while it is chosen.
    pub(crate) chosen: Option<ColorToken>,
    pub(crate) is_lit: bool,
    /// Whether it has the focus ring.
    pub(crate) is_ringed: bool,
}

/// Whether the theme marks a chosen option with a line under it, and the choice has no ground.
fn has_underline(pen: Pen<'_>) -> bool {
    pen.length(LengthToken::SelectedOptionUnderlineWidth) > 0.0
}

/// The space around the options of a choice.
pub(crate) fn choice_padding(pen: Pen<'_>) -> f32 {
    if has_underline(pen) {
        0.0
    } else {
        pen.length(LengthToken::SmallSpace) / 2.0
    }
}

/// The `options` of a choice in `place`.
pub(crate) fn choice(
    place: Rect,
    options: &[Choice<'_>],
    is_open: bool,
    pen: Pen<'_>,
) -> Vec<Command> {
    let mut commands = Vec::new();
    if has_underline(pen) {
        let line = pen.length(LengthToken::ThinLineWidth);
        commands.push(fill(foot(place, line), ColorToken::Divider));
    } else {
        commands.push(fill_round(place, ColorToken::Track, pen.lengths));
    }
    for option in options {
        commands.extend(one_option(option, (BODY, CHOSEN), is_open, pen));
    }
    commands
}

/// The units a size can be typed in, in the field.
pub(crate) fn units(options: &[Choice<'_>], is_open: bool, pen: Pen<'_>) -> Vec<Command> {
    let styles = (TINY, TINY_STRONG);
    let mut commands = Vec::new();
    for option in options {
        if option.chosen.is_some() && !has_underline(pen) {
            commands.push(fill_round(option.place, ColorToken::Track, pen.lengths));
            let edge = if is_open {
                ColorToken::Border
            } else {
                FAINT_EDGE
            };
            commands.push(outline(option.place, edge, pen.lengths));
            commands.extend(option_text(option, styles, is_open, pen));
        } else {
            commands.extend(one_option(option, styles, is_open, pen));
        }
    }
    commands
}

fn one_option(
    option: &Choice<'_>,
    styles: (Style, Style),
    is_open: bool,
    pen: Pen<'_>,
) -> Vec<Command> {
    let mut commands = Vec::new();
    if option.chosen.is_some() {
        commands.extend(if is_open {
            chosen_ground(option.place, pen.lengths)
        } else {
            faint_ground(option.place, pen)
        });
    } else if option.is_lit {
        commands.push(fill_round(option.place, ColorToken::Hover, pen.lengths));
    }
    commands.extend(option_text(option, styles, is_open, pen));
    commands
}

/// The edge of a field, and of what is chosen, in a form that is closed: a grey that is half see-through in most themes,
/// so that it's about half as strong as in an open one.
const FAINT_EDGE: ColorToken = ColorToken::NeutralFill;

/// What is under a chosen option in `place` of a form that is closed.
fn faint_ground(place: Rect, pen: Pen<'_>) -> Vec<Command> {
    let line = pen.length(LengthToken::SelectedOptionUnderlineWidth);
    if line > 0.0 {
        return vec![fill(foot(place, line), ColorToken::Border)];
    }
    vec![
        fill_round(place, ColorToken::SelectedOption, pen.lengths),
        outline(place, FAINT_EDGE, pen.lengths),
    ]
}

fn option_text(
    option: &Choice<'_>,
    (text, chosen): (Style, Style),
    is_open: bool,
    pen: Pen<'_>,
) -> Vec<Command> {
    let (style, color) = match option.chosen {
        Some(color) => (chosen, color),
        None if option.is_lit => (text, ColorToken::Text),
        None => (text, ColorToken::TextMuted),
    };
    let text = pen.fitted(option.text, style, option.place.width);
    let inks = inks(color, is_open).into_iter();
    let mut commands: Vec<Command> = inks
        .map(|color| pen.write_centred(&text, option.place, (style, color)))
        .collect();
    if option.is_ringed {
        commands.push(focus_ring(option.place, pen.lengths));
    }
    commands
}

/// The space on both sides of a unit's name.
fn beside_unit(pen: Pen<'_>) -> f32 {
    2.0 * (1.25 * pen.length(LengthToken::SmallSpace) + pen.length(LengthToken::ThinLineWidth))
}

/// How wide the option `text` of the units is.
pub(crate) fn unit_width(text: &str, pen: Pen<'_>) -> f32 {
    let width = pen.advance(text, TINY_STRONG) + beside_unit(pen);
    width.max(unit_height(pen))
}

/// The unit `name` with as much of it as an option so wide has room for.
pub(crate) fn short_unit(name: &str, width: f32, pen: Pen<'_>) -> String {
    let short = pen.fitted(name, TINY_STRONG, width - beside_unit(pen));
    if short.is_empty() {
        "…".to_owned()
    } else {
        short
    }
}

pub(crate) fn unit_height(pen: Pen<'_>) -> f32 {
    pen.length(LengthToken::ControlHeight) - pen.length(LengthToken::MediumSpace)
}

/// What the user can do with a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// Type in it.
    Open,
    /// Read it, while other parts of the order can be changed.
    Fixed,
    /// Read it, as all of the order.
    Closed,
}

/// How a field is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldLook {
    pub(crate) access: Access,
    /// Whether it keeps the order from going.
    pub(crate) is_marked: bool,
    pub(crate) is_focused: bool,
}

/// The box of a field, under its text.
pub(crate) fn field(place: Rect, look: FieldLook, pen: Pen<'_>) -> Vec<Command> {
    let edge = match look.access {
        Access::Open | Access::Fixed if look.is_marked => ColorToken::Danger,
        Access::Open => ColorToken::Border,
        Access::Fixed => ColorToken::Divider,
        Access::Closed => FAINT_EDGE,
    };
    let mut commands = Vec::new();
    if look.access == Access::Open {
        commands.push(fill_round(place, ColorToken::Background, pen.lengths));
    }
    commands.push(outline(place, edge, pen.lengths));
    if look.is_focused {
        // Around the box, so that its edge still says whether something is wrong.
        let away = pen.length(LengthToken::FocusWidth) + pen.length(LengthToken::ThinLineWidth);
        commands.push(focus_ring(inset(place, -away), pen.lengths));
    }
    commands
}

/// Where a text stands across its place, as the share of the space left over that is before it.
const CENTRED: f32 = 0.5;
const RIGHT: f32 = 1.0;

/// `text` in `style`, or as much smaller as it takes to fit in `place`.
fn write_whole(
    text: &str,
    place: Rect,
    before: f32,
    (style, color): (Style, ColorToken),
    pen: Pen<'_>,
) -> Command {
    let measured = |pixels: f32| {
        pen.measure.measure(&Run {
            content: text,
            size: pixels,
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(style.weight),
        })
    };
    let mut pixels = pen.length(style.size);
    let mut metrics = measured(pixels);
    // Half the size isn't always half as wide.
    for _ in 0..3 {
        if metrics.advance <= place.width {
            break;
        }
        pixels *= place.width / metrics.advance;
        metrics = measured(pixels);
    }
    let left = place.x + before * (place.width - metrics.advance);
    let top = place.y + (place.height - metrics.height()) / 2.0;
    Command::Text {
        origin: Point::new(left, top + metrics.ascent),
        content: text.to_owned(),
        size: Length::Pixels(pixels),
        color: color.into(),
        font: Font::Token(FontToken::Ui),
        weight: Weight::Token(style.weight),
    }
}

/// What of the number `text` has to show for nobody to take it for another: all digits before the point
/// and the first one after it. Nothing of a text that is no number.
fn least_of(text: &str) -> &str {
    let is_in_number = |letter: char| letter.is_ascii_digit() || matches!(letter, ',' | '.');
    if !text.chars().all(is_in_number) {
        return "";
    }
    match text.split_once('.') {
        Some((whole, decimals)) if !decimals.contains([',', '.']) => {
            text.get(..whole.len() + 2).unwrap_or(text)
        }
        _ => text,
    }
}

/// A text in a field that nobody types in now, or what an empty one shows, up to the right of `place`.
/// A long one is smaller, and one that is too long even then says that it goes on. It never does so
/// before the point of a number, which gets smaller still.
pub(crate) fn in_field(text: &str, place: Rect, color: ColorToken, pen: Pen<'_>) -> Command {
    let styles = [BODY, SMALL, TINY];
    let fits = |style: &Style| pen.fits(text, *style, place.width);
    if let Some(style) = styles.into_iter().find(fits) {
        return pen.write_right(text, place, (style, color));
    }
    let least = least_of(text);
    let cut = pen.fitted(text, TINY, place.width);
    if cut.starts_with(least) {
        return pen.write_right(&cut, place, (TINY, color));
    }
    let goes_on = if least == text { "" } else { "…" };
    write_whole(
        &format!("{least}{goes_on}"),
        place,
        RIGHT,
        (TINY, color),
        pen,
    )
}

/// What stands under a field.
pub(crate) fn caption(place: Rect, words: &Words, is_open: bool, pen: Pen<'_>) -> Option<Command> {
    let style = match words.ink {
        Ink::Warning | Ink::Danger => TINY_STRONG,
        Ink::Text | Ink::Muted | Ink::Up | Ink::Down => TINY,
    };
    // As far in as the letters of the box above.
    let place = Rect {
        width: place.width - pen.length(LengthToken::SmallSpace) / 2.0,
        ..place
    };
    let text = first_that_fits(&words.texts, style, place.width, pen)?;
    let color = or_faded(color(words.ink), is_open);
    Some(pen.write_right(text, place, (style, color)))
}

/// What a sale does to the orders that rest.
pub(crate) fn changes(place: Rect, texts: &[String], pen: Pen<'_>) -> Option<Command> {
    let text = first_that_fits(texts, SMALL, place.width, pen)?;
    Some(pen.write(text, place.x, place, (SMALL, ColorToken::TextMuted)))
}

/// The sums under a rule. They stay as they are in a closed form, since they say what is at stake.
pub(crate) fn sums(places: &[Rect], lines: &[Line], pen: Pen<'_>) -> Vec<Command> {
    let mut commands = Vec::new();
    if let Some(first) = places.first() {
        let rule = Rect {
            y: first.y - pen.length(LengthToken::MediumSpace),
            height: pen.length(LengthToken::ThinLineWidth),
            ..*first
        };
        commands.push(fill(rule, ColorToken::Divider));
    }
    for (place, line) in places.iter().zip(lines) {
        let (style, label) = if line.is_strong {
            (STRONG, ColorToken::Text)
        } else {
            (SMALL, ColorToken::TextMuted)
        };
        let value = color(line.ink);
        let used = pen.advance(line.label, style) + pen.length(LengthToken::MediumSpace);
        if pen.fits(&line.value, style, place.width - used) {
            commands.push(pen.write(line.label, place.x, *place, (style, label)));
        }
        commands.push(pen.write_right(&line.value, *place, (style, value)));
    }
    commands
}

/// The note in `place`.
pub(crate) fn note(place: Rect, note: &Note, pen: Pen<'_>) -> Vec<Command> {
    let color = match note.edge {
        Edge::Quiet => ColorToken::Border,
        Edge::Warning => ColorToken::Warning,
        Edge::Danger => ColorToken::Danger,
    };
    let edge = Rect {
        width: 0.75 * pen.length(LengthToken::SmallSpace),
        ..place
    };
    let mut commands = vec![
        fill_round(place, ColorToken::Track, pen.lengths),
        // The edge has the box's corners.
        Command::Clip {
            offset: Point::new(0.0, 0.0),
            rect: edge,
            commands: vec![fill_round(place, color, pen.lengths)],
        },
    ];
    let left = place.x + edge.width + pen.length(LengthToken::MediumSpace);
    let width = place.x + place.width - pen.length(LengthToken::MediumSpace) - left;
    let mut write = |text: &str, place: Rect, (style, color): (Style, ColorToken)| {
        let text = cut_between_words(text, style, width, pen);
        commands.push(pen.write(&text, left, place, (style, color)));
    };
    let head = (STRONG, ColorToken::Text);
    if note.more.is_empty() {
        write(&note.head, place, head);
    } else {
        let [above, below] = halves(inset(place, pen.length(LengthToken::SmallSpace)));
        write(&note.head, above, head);
        write(&note.more, below, (SMALL, ColorToken::TextMuted));
    }
    commands
}

/// The upper and the lower half of `place`.
fn halves(place: Rect) -> [Rect; 2] {
    let height = place.height / 2.0;
    let above = Rect { height, ..place };
    let below = Rect {
        y: place.y + height,
        ..above
    };
    [above, below]
}

/// What a press on the button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Does {
    Nothing,
    SendsOnPaper,
    /// It sends an order of real money.
    SendsLive,
    /// It empties the form.
    StartsOver,
}

/// Where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    /// Somewhere else.
    Elsewhere,
    /// On the button.
    Button,
    /// On it, and pressed down there.
    Held,
}

/// How the button is.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ButtonLook {
    pub(crate) does: Does,
    pub(crate) over: Over,
    /// Whether it has the focus ring.
    pub(crate) is_ringed: bool,
}

/// `name` and the size without its coin, and then as much of the coin's name as has room beside it, or
/// `None` if that is too little to tell it by.
fn with_short_coin(words: &ButtonWords, style: Style, width: f32, pen: Pen<'_>) -> Option<String> {
    let [with_coin, alone] = words.sizes.as_slice() else {
        return None;
    };
    let coin = with_coin.strip_prefix(alone.as_str())?.trim_start();
    let text = format!("{} {alone} ", words.name);
    let coin = pen.fitted(coin, style, width - pen.advance(&text, style));
    let letters = coin.chars().filter(|letter| letter.is_alphanumeric());
    (letters.count() >= LEAST_COIN).then(|| format!("{text}{coin}"))
}

/// How many letters of a coin's name tell it from most others.
const LEAST_COIN: usize = 3;

/// `words` in the middle of the button `place`. The whole size is always there: beside a coin's name
/// that is cut short if both don't fit, then without it, then smaller, then on a line of its own.
fn on_button(place: Rect, words: &ButtonWords, color: ColorToken, pen: Pen<'_>) -> Vec<Command> {
    let ButtonWords { name, sizes } = words;
    let place = Rect {
        x: place.x + pen.length(LengthToken::MediumSpace),
        width: (place.width - 2.0 * pen.length(LengthToken::MediumSpace)).max(0.0),
        ..place
    };
    let Some(shortest) = sizes.last() else {
        return vec![write_whole(name, place, CENTRED, (BUTTON, color), pen)];
    };
    let texts: Vec<String> = sizes.iter().map(|size| format!("{name} {size}")).collect();
    let whole = texts
        .first()
        .filter(|text| pen.fits(text, BUTTON, place.width));
    let whole = whole.cloned();
    let short = || with_short_coin(words, BUTTON, place.width, pen);
    if let Some(text) = whole.or_else(short) {
        return vec![pen.write_centred(&text, place, (BUTTON, color))];
    }
    for style in [BUTTON, STRONG] {
        if let Some(text) = first_that_fits(&texts, style, place.width, pen) {
            return vec![pen.write_centred(text, place, (style, color))];
        }
    }
    let [above, below] = halves(place);
    let size = first_that_fits(sizes, STRONG, place.width, pen).unwrap_or(shortest);
    let lines = [(name.as_str(), above), (size, below)];
    lines
        .map(|(text, line)| write_whole(text, line, CENTRED, (STRONG, color), pen))
        .into()
}

/// The button with `words`. One of real money is filled, and one on paper has a
/// dashed edge, so that they differ without their colour. One that sends nothing has a plain edge.
pub(crate) fn button(
    place: Rect,
    words: &ButtonWords,
    look: ButtonLook,
    pen: Pen<'_>,
) -> Vec<Command> {
    let mut commands = Vec::new();
    let grounds: &[ColorToken] = match look.over {
        Over::Elsewhere => &[],
        Over::Button => &[ColorToken::Hover],
        // These two are nearly alike in most themes, so only both together differ from the first. The
        // one below covers what is under it in Swiss.
        Over::Held => &[ColorToken::Track, ColorToken::Hover],
    };
    let grounds = grounds
        .iter()
        .map(|&ground| fill_round(place, ground, pen.lengths));
    let text = match look.does {
        Does::Nothing => {
            commands.push(fill_round(place, ColorToken::Track, pen.lengths));
            commands.push(outline(place, ColorToken::Divider, pen.lengths));
            ColorToken::TextFaint
        }
        Does::SendsLive => {
            let ground = match look.over {
                Over::Elsewhere => ColorToken::Accent,
                Over::Button | Over::Held => ColorToken::AccentHover,
            };
            commands.push(fill_round(place, ground, pen.lengths));
            ColorToken::OnAccent
        }
        Does::SendsOnPaper => {
            let edge = match look.over {
                Over::Elsewhere => ColorToken::TextMuted,
                Over::Button | Over::Held => ColorToken::Text,
            };
            commands.extend(grounds);
            commands.push(dashed(place, edge, pen));
            ColorToken::Text
        }
        Does::StartsOver => {
            commands.extend(grounds);
            commands.push(outline(place, ColorToken::Border, pen.lengths));
            ColorToken::Text
        }
    };
    commands.extend(on_button(place, words, text, pen));
    if look.is_ringed {
        let away = pen.length(LengthToken::FocusWidth) + pen.length(LengthToken::ThinLineWidth);
        commands.push(focus_ring(inset(place, -away), pen.lengths));
    }
    commands
}

/// A dashed line inside the edge of `place`, with the round corners of a control.
fn dashed(place: Rect, color: ColorToken, pen: Pen<'_>) -> Command {
    let width = pen.length(LengthToken::ThinLineWidth);
    let radius = pen.length(LengthToken::SmallRadius) - width / 2.0;
    let mut points = shadow::rounded_outline(inset(place, width / 2.0), radius);
    points.extend(points.first().copied());
    Command::Polyline {
        stroke: Stroke {
            color: color.into(),
            width: Length::Token(LengthToken::ThinLineWidth),
            dash: DashPattern::new(&[3.0])
                .unwrap_or(DashPattern::DASHED)
                .into(),
        },
        points,
    }
}

/// `commands` moved right and down by `by`, where they show only in `place`.
pub(crate) fn moved(commands: Vec<Command>, by: Point, place: Rect) -> Command {
    Command::Clip {
        offset: by,
        rect: Rect {
            x: place.x - by.x,
            y: place.y - by.y,
            ..place
        },
        commands,
    }
}
