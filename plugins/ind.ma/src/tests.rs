use achart_host_wasmtime::testing::{compare, plugin_node, read_settings_schema};
use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnType, ColumnValues, Context, Dataset, Input, Node, Precision,
    Rng, Timestamp, Validity,
};
use achart_sdk::settings_schema::{FieldKind, ToSchema as _};
use achart_sdk::{Settings, SettingsCodec as _};

use crate::average::Average;
use crate::{SETTINGS, TYPES, moving_average};

/// Fuel for each request, far more than a few rows take.
const FUEL: u64 = 100_000_000;

fn settings(kind: &str, length: i64) -> Settings {
    SETTINGS
        .to_schema()
        .defaults()
        .with("type", kind)
        .with("length", length)
}

/// Rows keyed by `time`, from `first` on, with `values` in the column `name`.
fn rows(name: &str, first: i64, values: &[f64]) -> Dataset {
    let times = (first..).take(values.len()).map(Timestamp).collect();
    Dataset::new(
        vec![
            Column::new("time", ColumnValues::Timestamp(times)),
            Column::new(name, ColumnValues::F64(values.to_vec())),
        ],
        Some("time"),
    )
    .unwrap()
}

/// The changes `average` answers `change` with, which brought its input to `dataset`.
fn update(average: &mut Average, dataset: &Dataset, change: Change) -> Vec<Change> {
    let starting_over = matches!(change, Change::Reset(_));
    let mut rng = Rng::new(0);
    let mut context = Context::new(Timestamp(0), &mut rng, starting_over);
    let input = Input {
        dataset,
        changes: &[change],
    };
    let mut outputs = average.update(&mut context, &[input]).unwrap();
    assert_eq!(outputs.len(), 1, "one output");
    outputs.remove(0)
}

#[test]
fn the_wasm_build_averages_as_the_native_node_through_every_kind_of_change() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let steps = [
        Change::Reset(rows("close", 1, &[2.0, 4.0])),
        Change::Append(rows("close", 3, &[7.0])),
        Change::UpdateLast(rows("close", 3, &[9.0])),
        Change::Revise {
            rows: 1..2,
            with: rows("close", 2, &[6.0]),
        },
    ]
    .map(|change| vec![vec![change]]);
    let cases = [
        // A length of 3 weighs each new value by one half.
        ("ema", 3, rows("ma", 1, &[2.0, 4.0, 6.5])),
        // The first value is at the second row, once two rows are there.
        ("sma", 2, rows("ma", 2, &[4.0, 7.5])),
    ];
    for (kind, length, expected) in cases {
        let settings = settings(kind, length);
        let plugin = plugin_node(&wasm, &settings.encode().unwrap(), FUEL).unwrap();
        let native = moving_average(&settings).unwrap();
        let outputs = compare(Box::new(native), plugin, &steps).unwrap();
        assert_eq!(outputs, [Some(expected)], "{kind}");
    }
}

#[test]
fn a_new_bar_and_a_forming_bar_send_one_row() {
    let mut average = moving_average(&settings("ema", 3)).unwrap();
    let mut close = rows("close", 1, &[2.0, 4.0]);
    assert_eq!(
        update(&mut average, &close, Change::Reset(close.clone())),
        [Change::Reset(rows("ma", 1, &[2.0, 3.0]))]
    );
    let steps = [
        (
            Change::Append(rows("close", 3, &[7.0])),
            Change::Append(rows("ma", 3, &[5.0])),
        ),
        (
            Change::UpdateLast(rows("close", 3, &[9.0])),
            Change::UpdateLast(rows("ma", 3, &[6.0])),
        ),
    ];
    for (change, expected) in steps {
        change.apply(&mut close).unwrap();
        assert_eq!(update(&mut average, &close, change), [expected]);
    }
}

#[test]
fn the_average_keeps_the_columns_decimals_and_gaps() {
    let times = ColumnValues::Timestamp(vec![Timestamp(1), Timestamp(2)]);
    let values = ColumnValues::F64(vec![2.0, 0.0]);
    let validity = Validity::from_bools([true, false]);
    let meta = ColumnMeta {
        precision: Precision::Decimals(1),
        ..ColumnMeta::default()
    };
    let close = Dataset::new(
        vec![
            Column::new("time", times),
            Column::with_validity("close", values, validity).with_meta(meta.clone()),
        ],
        Some("time"),
    )
    .unwrap();
    let mut average = moving_average(&settings("ema", 3)).unwrap();
    let changes = update(&mut average, &close, Change::Reset(close.clone()));
    let [Change::Reset(rows)] = &changes[..] else {
        panic!("the first update resets: {changes:?}");
    };
    let column = rows.column("ma").unwrap();
    assert_eq!(column.meta, meta, "as many decimals as the close");
    assert_eq!(
        (column.is_valid(0), column.is_valid(1)),
        (true, false),
        "no value where the close has none"
    );
}

#[test]
fn every_type_has_the_same_ports() {
    for choice in TYPES {
        let average = moving_average(&settings(choice.value, 5).with("source", "high")).unwrap();
        let input = &average.inputs()[0];
        assert_eq!(input.columns[0].name, "high", "{}", choice.value);
        let outputs = average.outputs();
        let columns: Vec<_> = outputs[0]
            .columns
            .iter()
            .map(|column| (column.name.as_str(), column.column_type))
            .collect();
        assert_eq!(
            columns,
            [("time", ColumnType::Timestamp), ("ma", ColumnType::F64)],
            "{}",
            choice.value
        );
    }
}

#[test]
fn the_module_declares_the_schema_its_code_reads() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let schema = SETTINGS.to_schema();
    assert_eq!(read_settings_schema(&wasm).unwrap().as_ref(), Some(&schema));
    let defaults = schema.defaults();
    assert_eq!(
        (
            defaults.str("type"),
            defaults.int("length"),
            defaults.str("source")
        ),
        (Ok("ema"), Ok(20), Ok("close"))
    );
    let FieldKind::Choice { options, .. } = SETTINGS.groups[0].fields[0].kind else {
        panic!("the type is a choice");
    };
    assert_eq!(options, TYPES);
}

#[test]
fn settings_out_of_range_are_refused() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let start = |settings: &Settings| plugin_node(&wasm, &settings.encode().unwrap(), FUEL);
    for length in [1, 10_000] {
        assert!(start(&settings("sma", length)).is_ok(), "{length}");
    }
    for (field, bad) in [
        ("length", settings("sma", 0)),
        ("length", settings("ema", 10_001)),
        ("type", settings("wma", 20)),
    ] {
        let Err(refusal) = start(&bad) else {
            panic!("the host took a bad {field}");
        };
        assert!(refusal.message.contains(field), "{}", refusal.message);
    }
    // A test that builds the node natively skips the host's check.
    for bad in [
        settings("sma", 0),
        settings("ema", -1),
        settings("wma", 20),
        Settings::new(),
    ] {
        assert!(moving_average(&bad).is_err(), "{bad:?}");
    }
}
