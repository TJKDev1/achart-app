use achart_host_wasmtime::testing::plugin_tool;
use achart_sdk::core::Timestamp;
use achart_sdk::draw::theme::{ColorToken, DashToken, LengthToken};
use achart_sdk::draw::{Command, Point, Stroke};
use achart_sdk::tools::{Drag, Frame, Look, Part, Tool, Trendline};
use achart_sdk::view::{LinearScale, Span, TimeScale, XScale, YScale};

/// Fuel for each call, far more than a line takes.
const FUEL: u64 = 10_000_000;

fn frame() -> Frame {
    let time = TimeScale::new(Timestamp(0), Timestamp(1_000), Span::new(0.0, 800.0)).unwrap();
    let price = LinearScale::new(Span::new(90.0, 110.0), Span::new(400.0, 0.0)).unwrap();
    Frame {
        x: XScale::Time(time),
        y: YScale::Linear(price),
    }
}

#[test]
fn the_plugin_makes_drawings_the_engines_trend_line_reads() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let tool = plugin_tool(&wasm, FUEL).unwrap();
    assert_eq!(tool.kind(), "tool.trendline");
    let from = Point::new(80.0, 300.0);
    let created = tool.create(from, &frame()).unwrap();
    assert_eq!(created, Trendline.create(from, &frame()).unwrap());
    let drag = Drag {
        part: Part::Handle(1),
        from,
        to: Point::new(400.0, 100.0),
    };
    let state = tool.drag(&created.state, drag, &frame()).unwrap();
    assert_eq!(
        state,
        Trendline.drag(&created.state, drag, &frame()).unwrap()
    );
}

#[test]
fn a_line_draws_with_the_themes_drawing_tokens() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let tool = plugin_tool(&wasm, FUEL).unwrap();
    let state = tool
        .create(Point::new(80.0, 300.0), &frame())
        .unwrap()
        .state;
    let drawn = tool.draw(&state, &frame(), Look::Plain).unwrap();
    let [Command::Segments { stroke, .. }] = &drawn.commands[..] else {
        panic!("one line: {:?}", drawn.commands);
    };
    assert_eq!(
        *stroke,
        Stroke {
            color: ColorToken::Drawing.into(),
            width: LengthToken::DrawingWidth.into(),
            dash: DashToken::Drawing.into(),
        }
    );
}
