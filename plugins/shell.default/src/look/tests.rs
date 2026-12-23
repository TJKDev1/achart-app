//! What each [`Look`] changes in a control's drawing, and that a drawing outside the control stays.

use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Dash, Font, Length, Paint, Point, Rect, Stroke, Weight};

use super::{Look, restyle};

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

#[test]
fn a_filled_control_that_is_on_loses_its_outline() {
    let on = vec![
        fill(10.0, ColorToken::SelectedOption),
        outline(10.0, ColorToken::SelectedOptionEdge),
        text(12.0, ColorToken::Text),
    ];
    assert_eq!(
        restyle(on, &[(CONTROL, Look::Filled)]),
        [fill(10.0, ColorToken::Track), text(12.0, ColorToken::Text),]
    );
    let ring = vec![outline(10.0, ColorToken::Focus)];
    assert_eq!(
        restyle(ring.clone(), &[(CONTROL, Look::Filled)]),
        ring,
        "the focus ring stays"
    );
}

#[test]
fn a_filled_control_that_a_theme_underlines_is_filled_as_well() {
    let line = Command::FillRects {
        color: ColorToken::SelectedOptionUnderline.into(),
        rects: vec![Rect {
            y: 18.0,
            height: 2.0,
            ..CONTROL
        }],
    };
    assert_eq!(
        restyle(vec![line], &[(CONTROL, Look::Filled)]),
        [fill(10.0, ColorToken::Track)]
    );
}

#[test]
fn a_quiet_control_mutes_its_plain_labels_only() {
    let drawn = vec![
        fill(10.0, ColorToken::Surface2),
        text(12.0, ColorToken::Text),
        text(20.0, ColorToken::Accent),
    ];
    assert_eq!(
        restyle(drawn, &[(CONTROL, Look::Quiet)]),
        [
            fill(10.0, ColorToken::Surface2),
            text(12.0, ColorToken::TextMuted),
            text(20.0, ColorToken::Accent),
        ]
    );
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
