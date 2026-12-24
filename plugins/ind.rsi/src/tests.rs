use achart_host_wasmtime::testing::{compare, plugin_node, read_settings_schema};
use achart_indicator_maths::{Indicator as _, Rsi};
use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnType, ColumnValues, Context, Dataset, Input, Licence,
    LicenceRule, Node, Precision, Rng, Timestamp, Validity,
};
use achart_sdk::settings_schema::ToSchema as _;
use achart_sdk::{Settings, SettingsCodec as _};

use crate::node::RelativeStrength;
use crate::{SETTINGS, relative_strength};

/// Fuel for each request: the desktop host's `FUEL_PER_REQUEST`.
const FUEL: u64 = 100_000_000;

/// The closes of a worked example of a 14-bar index that is widely used to check one, from the
/// `ChartSchool` pages of `StockCharts`.
const CLOSES: [f64; 20] = [
    44.3389, 44.0902, 44.1497, 43.6124, 44.3278, 44.8264, 45.0955, 45.4245, 45.8433, 46.0826,
    45.8931, 46.0328, 45.6140, 46.2820, 46.2820, 46.0028, 46.0328, 46.4116, 46.2222, 45.6439,
];
/// Its index of the last six of them, to two decimals.
const INDEX: [f64; 6] = [70.53, 66.32, 66.55, 69.41, 66.36, 57.97];

fn settings(length: i64) -> Settings {
    SETTINGS.to_schema().defaults().with("length", length)
}

/// Rows keyed by `time`, from `first` on, with `values` in the column `name` where they have one.
fn rows(name: &str, first: i64, values: &[Option<f64>]) -> Dataset {
    let times = (first..).take(values.len()).map(Timestamp).collect();
    let numbers = values.iter().map(|value| value.unwrap_or(0.0)).collect();
    let validity = Validity::from_bools(values.iter().map(Option::is_some));
    let meta = ColumnMeta {
        precision: if name == "rsi" {
            Precision::Decimals(2)
        } else {
            Precision::Auto
        },
        ..ColumnMeta::default()
    };
    Dataset::new(
        vec![
            Column::new("time", ColumnValues::Timestamp(times)),
            Column::with_validity(name, ColumnValues::F64(numbers), validity).with_meta(meta),
        ],
        Some("time"),
    )
    .unwrap()
}

fn closes(first: i64, values: &[f64]) -> Dataset {
    let values: Vec<_> = values.iter().copied().map(Some).collect();
    rows("close", first, &values)
}

/// The index of `values` that the maths `ChartScript` runs gives, a row at a time.
fn by_the_maths(length: u32, values: &[Option<f64>]) -> Vec<Option<f64>> {
    let mut rsi = Rsi::new(length).unwrap();
    values.iter().map(|&value| rsi.push(value)).collect()
}

/// The changes `node` answers `changes` with, which brought its input to `dataset`.
fn update(node: &mut RelativeStrength, dataset: &Dataset, changes: &[Change]) -> Vec<Change> {
    let starting_over = matches!(changes, [Change::Reset(_)]);
    let mut rng = Rng::new(0);
    let mut context = Context::new(Timestamp(0), &mut rng, starting_over);
    let input = Input { dataset, changes };
    let mut outputs = node.update(&mut context, &[input]).unwrap();
    assert_eq!(outputs.len(), 1, "one output");
    outputs.remove(0)
}

/// The values in the `rsi` column of `rows`.
fn index_of(rows: &Dataset) -> Vec<Option<f64>> {
    let column = rows.column("rsi").unwrap();
    let ColumnValues::F64(values) = &column.values else {
        panic!("numbers");
    };
    let valid = |(row, &value): (usize, &f64)| column.is_valid(row).then_some(value);
    values.iter().enumerate().map(valid).collect()
}

#[test]
fn the_index_has_the_values_of_a_known_example() {
    let mut node = relative_strength(&settings(14)).unwrap();
    let input = closes(1, &CLOSES);
    let sent = update(&mut node, &input, &[Change::Reset(input.clone())]);
    let [Change::Reset(output)] = &sent[..] else {
        panic!("the first update resets: {sent:?}");
    };
    let index = index_of(output);
    assert_eq!(index[..14], [None; 14], "14 changes need 15 closes");
    for (value, expected) in index[14..].iter().zip(INDEX) {
        let value = value.expect("a value from the 15th close on");
        assert!((value - expected).abs() < 0.006, "{value} for {expected}");
    }
    let maths = by_the_maths(14, &CLOSES.map(Some));
    assert_eq!(index, maths, "to the bit, as a script's");
}

#[test]
fn fewer_bars_than_the_length_have_no_index() {
    let mut node = relative_strength(&settings(20)).unwrap();
    let mut input = closes(1, &CLOSES);
    let sent = update(&mut node, &input, &[Change::Reset(input.clone())]);
    assert_eq!(sent, [Change::Reset(rows("rsi", 1, &[None; 20]))]);
    // One more is the 20th change.
    let bar = Change::Append(closes(21, &[46.2122]));
    bar.apply(&mut input).unwrap();
    let sent = update(&mut node, &input, &[bar]);
    let [Change::Append(row)] = &sent[..] else {
        panic!("one row: {sent:?}");
    };
    assert!(index_of(row)[0].is_some());
}

#[test]
fn a_gap_has_no_index_and_the_next_bar_carries_on() {
    let mut values = CLOSES.map(Some);
    values[5] = None;
    values[16] = None;
    // A number that isn't finite counts as missing.
    values[17] = Some(f64::NAN);
    let mut node = relative_strength(&settings(3)).unwrap();
    let input = rows("close", 1, &values);
    let sent = update(&mut node, &input, &[Change::Reset(input.clone())]);
    let [Change::Reset(output)] = &sent[..] else {
        panic!("a reset: {sent:?}");
    };
    let index = index_of(output);
    for row in [5, 16, 17] {
        assert_eq!(index[row], None, "row {row}");
    }
    // As if those bars weren't there.
    let whole: Vec<_> = [&values[..5], &values[6..16], &values[18..]].concat();
    let carried = by_the_maths(3, &whole);
    assert_eq!(index[18..], carried[carried.len() - 2..]);
}

#[test]
fn a_new_bar_and_a_forming_bar_send_one_row() {
    let mut node = relative_strength(&settings(3)).unwrap();
    let mut input = closes(1, &CLOSES[..10]);
    drop(update(&mut node, &input, &[Change::Reset(input.clone())]));
    // The forming bar moves twice, then the next one opens and moves.
    let steps = [
        Change::UpdateLast(closes(10, &[47.0])),
        Change::UpdateLast(closes(10, &[45.0])),
        Change::Append(closes(11, &[45.5])),
        Change::UpdateLast(closes(11, &[44.0])),
        Change::Append(closes(12, &[44.5, 45.0, 45.5])),
    ];
    for change in steps {
        change.apply(&mut input).unwrap();
        let sent = update(&mut node, &input, std::slice::from_ref(&change));
        let (row, added) = match (&change, &sent[..]) {
            (Change::Append(bars), [Change::Append(row)]) => (row, bars.row_count()),
            (Change::UpdateLast(_), [Change::UpdateLast(row)]) => (row, 1),
            _ => panic!("the same change of the index: {sent:?}"),
        };
        assert_eq!(row.row_count(), added);
        let closes = input.column("close").unwrap();
        let ColumnValues::F64(values) = &closes.values else {
            panic!("numbers");
        };
        let values: Vec<_> = values.iter().copied().map(Some).collect();
        let maths = by_the_maths(3, &values);
        assert_eq!(index_of(row), maths[maths.len() - added..], "{change:?}");
    }
}

#[test]
fn the_wasm_build_agrees_with_the_native_node_through_every_kind_of_change() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let steps = [
        Change::Reset(closes(3, &CLOSES[2..8])),
        Change::Append(closes(9, &CLOSES[8..10])),
        Change::UpdateLast(closes(10, &[47.0])),
        // A corrected bar, then two older ones and a bar taken out.
        Change::Revise {
            rows: 3..4,
            with: closes(6, &[40.0]),
        },
        Change::Revise {
            rows: 0..0,
            with: closes(1, &CLOSES[..2]),
        },
        Change::Revise {
            rows: 8..9,
            with: closes(1, &[]),
        },
    ];
    let mut whole = closes(1, &[]);
    for step in &steps {
        step.apply(&mut whole).unwrap();
    }
    let steps = steps.map(|change| vec![vec![change]]);
    let settings = settings(2);
    let plugin = plugin_node(&wasm, &settings.encode().unwrap(), FUEL).unwrap();
    let native = relative_strength(&settings).unwrap();
    let outputs = compare(Box::new(native), plugin, &steps).unwrap();
    let mut once = relative_strength(&settings).unwrap();
    let sent = update(&mut once, &whole, &[Change::Reset(whole.clone())]);
    let [Change::Reset(expected)] = &sent[..] else {
        panic!("a reset: {sent:?}");
    };
    assert_eq!(outputs, [Some(expected.clone())], "as in one pass");
}

#[test]
fn no_bars_have_no_index() {
    let mut node = relative_strength(&settings(3)).unwrap();
    let input = closes(1, &[]);
    let sent = update(&mut node, &input, &[Change::Reset(input.clone())]);
    assert_eq!(sent, [Change::Reset(rows("rsi", 1, &[]))]);
}

#[test]
fn the_index_keeps_the_licence_of_its_source() {
    let licence = Licence {
        export: LicenceRule::Forbidden,
        ..Licence::default()
    };
    let meta = ColumnMeta {
        licence,
        ..ColumnMeta::default()
    };
    let times = (1..).take(CLOSES.len()).map(Timestamp).collect();
    let columns = vec![
        Column::new("time", ColumnValues::Timestamp(times)),
        Column::new("close", ColumnValues::F64(CLOSES.to_vec())).with_meta(meta),
    ];
    let input = Dataset::new(columns, Some("time")).unwrap();
    let mut node = relative_strength(&settings(3)).unwrap();
    let sent = update(&mut node, &input, &[Change::Reset(input.clone())]);
    let [Change::Reset(output)] = &sent[..] else {
        panic!("a reset: {sent:?}");
    };
    let index = output.column("rsi").unwrap();
    assert_eq!(index.meta.licence, licence);
}

#[test]
fn the_ports_name_the_source_and_the_index() {
    let node = relative_strength(&settings(14).with("source", "high")).unwrap();
    assert_eq!(node.inputs()[0].columns[0].name, "high");
    assert_eq!(node.inputs()[0].key, Some(ColumnType::Timestamp));
    let outputs = node.outputs();
    let columns: Vec<_> = outputs[0]
        .columns
        .iter()
        .map(|column| (column.name.as_str(), column.column_type))
        .collect();
    assert_eq!(
        columns,
        [("time", ColumnType::Timestamp), ("rsi", ColumnType::F64)]
    );
}

#[test]
fn the_module_declares_the_schema_its_code_reads() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let schema = SETTINGS.to_schema();
    assert_eq!(read_settings_schema(&wasm).unwrap().as_ref(), Some(&schema));
    let defaults = schema.defaults();
    let values = (defaults.int("length"), defaults.str("source"));
    assert_eq!(values, (Ok(14), Ok("close")));
}

#[test]
fn settings_out_of_range_are_refused() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let start = |settings: &Settings| plugin_node(&wasm, &settings.encode().unwrap(), FUEL);
    for length in [1, 10_000] {
        assert!(start(&settings(length)).is_ok(), "{length}");
        assert!(relative_strength(&settings(length)).is_ok(), "{length}");
    }
    for length in [0, 10_001] {
        let Err(refusal) = start(&settings(length)) else {
            panic!("the host took a length of {length}");
        };
        assert!(refusal.message.contains("length"), "{}", refusal.message);
    }
    // A test that builds the node natively skips the host's check.
    for bad in [settings(0), settings(-1), settings(10_001), Settings::new()] {
        let refusal = relative_strength(&bad).unwrap_err();
        assert!(refusal.contains("length"), "{refusal}");
    }
}

#[test]
fn many_bars_stay_within_the_hosts_fuel() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let many: Vec<f64> = (0..100_000).map(|row| f64::from(row % 97)).collect();
    let steps = [vec![vec![Change::Reset(closes(1, &many))]]];
    let settings = settings(14);
    let plugin = plugin_node(&wasm, &settings.encode().unwrap(), FUEL).unwrap();
    let native = relative_strength(&settings).unwrap();
    let outputs = compare(Box::new(native), plugin, &steps).unwrap_or_else(|error| {
        // The rest of the message is the outputs, 100,000 rows of them.
        let start: String = error.chars().take(300).collect();
        panic!("{start}")
    });
    assert_eq!(outputs[0].as_ref().map(Dataset::row_count), Some(100_000));
}

/// Each request may use fuel for a few hundred rows, so one that works out all of them fails.
#[test]
fn a_new_bar_and_a_forming_bar_cost_no_more_with_many_bars_before_them() {
    const FUEL_FOR_A_FEW: u64 = 1_000_000;
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let bars: Vec<f64> = (0..100).map(|row| f64::from(row % 7)).collect();
    let mut steps = vec![Change::Reset(closes(1, &bars))];
    steps.extend((1..50).map(|hundred| Change::Append(closes(1 + 100 * hundred, &bars))));
    steps.extend([9.0, 8.0].map(|close| Change::UpdateLast(closes(5_000, &[close]))));
    let steps: Vec<_> = steps.into_iter().map(|change| vec![vec![change]]).collect();
    let settings = settings(14);
    let plugin = plugin_node(&wasm, &settings.encode().unwrap(), FUEL_FOR_A_FEW).unwrap();
    let native = relative_strength(&settings).unwrap();
    let outputs = compare(Box::new(native), plugin, &steps).unwrap_or_else(|error| {
        let start: String = error.chars().take(300).collect();
        panic!("{start}")
    });
    assert_eq!(outputs[0].as_ref().map(Dataset::row_count), Some(5_000));
}
