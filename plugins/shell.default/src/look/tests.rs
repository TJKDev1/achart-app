//! What each [`Look`] changes in a control's drawing, and that a drawing outside the control stays.

use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Dash, Font, Length, Paint, Point, Rect, Stroke, Weight};

use super::{Edge, Look, Mark, On, restyle, upright};

const CONTROL: Rect = Rect {
    x: 10.0,
    y: 0.0,
    width: 20.0,
    height: 20.0,
};

fn fill(x: f32, color: ColorToken) -> Command {
    Command::FillRects {
        color: color.into(),
        rects: vec![Rect { x, ..CONTROL }],
    }
}

fn outline(x: f32, color: ColorToken) -> Command {
    Command::StrokeRects {
        stroke: stroke(color),
        rects: vec![Rect { x, ..CONTROL }],
    }
}

fn stroke(color: ColorToken) -> Stroke {
    Stroke {
        color: color.into(),
        width: Length::Token(LengthToken::ThinLineWidth),
        dash: Dash::SOLID,
    }
}

fn text(x: f32, color: ColorToken) -> Command {
    Command::Text {
        content: "4h".into(),
        origin: Point::new(x, 14.0),
        font: Font::Token(FontToken::Ui),
        size: Length::Token(LengthToken::TextMd),
        weight: Weight::Token(WeightToken::Text),
        color: Paint::Token(color),
    }
}

const MARK: Mark = Mark {
    edge: Edge::Left,
    width: 2.0,
    inset: 5.0,
};

/// A button that is on as `achart-ui` draws it.
fn on() -> Vec<Command> {
    vec![
        fill(10.0, ColorToken::SelectedOption),
        outline(10.0, ColorToken::SelectedOptionEdge),
        text(12.0, ColorToken::SelectedOptionText),
    ]
}

/// `rect` filled with `color`.
fn bar(color: ColorToken, rect: Rect) -> Command {
    Command::FillRects {
        color: color.into(),
        rects: vec![rect],
    }
}

#[test]
fn a_marked_button_is_filled_with_the_mark_on_its_edge() {
    let left = Rect {
        y: 5.0,
        width: 2.0,
        height: 10.0,
        ..CONTROL
    };
    let bottom = Rect {
        x: 15.0,
        y: 18.0,
        width: 10.0,
        height: 2.0,
    };
    for (edge, mark) in [(Edge::Left, left), (Edge::Bottom, bottom)] {
        let look = Look::Toggle(On::Marked(Mark { edge, ..MARK }));
        assert_eq!(
            restyle(on(), &[(CONTROL, look)]),
            [
                fill(10.0, ColorToken::PaletteSelectedRow),
                bar(ColorToken::SelectedRowMark, mark),
                text(12.0, ColorToken::PaletteText),
            ],
            "{edge:?}"
        );
    }
    let ring = vec![outline(10.0, ColorToken::Focus)];
    let marked = Look::Toggle(On::Marked(MARK));
    assert_eq!(
        restyle(ring.clone(), &[(CONTROL, marked)]),
        ring,
        "the focus ring stays"
    );
}

#[test]
fn a_mark_with_no_room_between_the_corners_has_no_length() {
    let mark = Mark {
        inset: 11.0,
        ..MARK
    };
    for edge in [Edge::Left, Edge::Bottom] {
        let Command::FillRects { rects, .. } = (Mark { edge, ..mark }).draw(CONTROL) else {
            panic!("a filled bar");
        };
        let long = rects[0].width.max(rects[0].height);
        assert!((long - 2.0).abs() < f32::EPSILON, "{rects:?}");
    }
}

#[test]
fn an_underlined_button_keeps_its_line_over_a_fill() {
    let foot = Rect {
        y: 18.0,
        height: 2.0,
        ..CONTROL
    };
    let line = bar(ColorToken::SelectedOptionUnderline, foot);
    let label = |color| text(12.0, color);
    assert_eq!(
        restyle(
            vec![line.clone(), label(ColorToken::SelectedOptionText)],
            &[(CONTROL, Look::Toggle(On::Underlined))]
        ),
        [
            fill(10.0, ColorToken::PaletteSelectedRow),
            line,
            label(ColorToken::PaletteText)
        ]
    );
}

#[test]
fn an_outlined_button_stays_as_it_is_drawn() {
    let look = Look::Toggle(On::Outlined);
    assert_eq!(restyle(on(), &[(CONTROL, look)]), on());
}

#[test]
fn a_theme_marks_underlines_or_else_outlines_what_is_on() {
    for (underline, mark, expected) in [
        (0.0, 2.0, On::Marked(MARK)),
        (2.0, 0.0, On::Underlined),
        (2.0, 2.0, On::Underlined),
        (0.0, 0.0, On::Outlined),
    ] {
        let mut lengths = Lengths::base();
        lengths.set_length(LengthToken::SelectedOptionUnderlineWidth, underline);
        lengths.set_length(LengthToken::SelectedRowMarkWidth, mark);
        lengths.set_length(LengthToken::MediumSpace, 5.0);
        assert_eq!(On::of(&lengths, Edge::Left), expected);
    }
}

#[test]
fn a_quiet_control_mutes_its_plain_labels_only() {
    let mut strong = text(24.0, ColorToken::Text);
    if let Command::Text { weight, .. } = &mut strong {
        *weight = Weight::Token(WeightToken::Strong);
    }
    let drawn = vec![
        fill(10.0, ColorToken::Surface2),
        text(12.0, ColorToken::Text),
        text(20.0, ColorToken::Accent),
        strong.clone(),
    ];
    // A button that can be on is as quiet while it's off, in each way a theme shows one that is on.
    let ways = [On::Marked(MARK), On::Underlined, On::Outlined].map(Look::Toggle);
    for look in ways.into_iter().chain([Look::Quiet]) {
        assert_eq!(
            restyle(drawn.clone(), &[(CONTROL, look)]),
            [
                fill(10.0, ColorToken::Surface2),
                text(12.0, ColorToken::TextMuted),
                text(20.0, ColorToken::Accent),
                strong.clone(),
            ],
            "{look:?}: a strong label says what is chosen"
        );
    }
}

#[test]
fn an_unlabelled_control_keeps_all_but_its_text() {
    let drawn = vec![
        outline(10.0, ColorToken::Border),
        text(12.0, ColorToken::Text),
    ];
    assert_eq!(
        restyle(drawn, &[(CONTROL, Look::Unlabelled)]),
        [outline(10.0, ColorToken::Border)]
    );
}

#[test]
fn each_control_gets_its_own_look_and_the_rest_none() {
    let next = Rect { x: 40.0, ..CONTROL };
    let drawn = vec![
        text(12.0, ColorToken::Text),
        text(42.0, ColorToken::Text),
        text(72.0, ColorToken::Text),
        Command::Clip {
            offset: Point::new(0.0, 0.0),
            rect: CONTROL,
            commands: Vec::new(),
        },
    ];
    let restyled = restyle(
        drawn.clone(),
        &[(CONTROL, Look::Quiet), (next, Look::Unlabelled)],
    );
    assert_eq!(
        restyled,
        [
            text(12.0, ColorToken::TextMuted),
            drawn[2].clone(),
            drawn[3].clone(),
        ]
    );
}

#[test]
fn only_the_icon_in_the_button_gets_an_upright_line() {
    let icon = |x: f32, line: [(f32, f32); 2]| {
        let at = |(dx, y): (f32, f32)| Point::new(x + dx, y);
        let frame = [
            (0.0, 4.0),
            (12.0, 4.0),
            (12.0, 14.0),
            (0.0, 14.0),
            (0.0, 4.0),
        ];
        [frame.map(at).to_vec(), line.map(at).to_vec()].map(|points| Command::Polyline {
            stroke: stroke(ColorToken::Text),
            points,
        })
    };
    let level = [(0.0, 10.0), (12.0, 10.0)];
    let mut commands = [icon(14.0, level), icon(44.0, level)].concat();
    upright(&mut commands, CONTROL);
    let turned = icon(14.0, [(8.0, 4.0), (8.0, 14.0)]);
    assert_eq!(commands, [turned, icon(44.0, level)].concat());
}
