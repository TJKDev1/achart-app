use super::{Trend, change, exact, price};

#[test]
fn a_price_groups_its_thousands() {
    for (value, decimals, text) in [
        (67_412.5, Some(2), "67,412.50"),
        (1_234_567.0, Some(0), "1,234,567"),
        (123.0, Some(1), "123.0"),
        (1_000.0, None, "1,000"),
        (1_234_567.25, None, "1,234,567"),
        (46_897.6, None, "46,897.6"),
        (-1_500.25, Some(2), "\u{2212}1,500.25"),
        (0.5, None, "0.5"),
        (0.0, Some(2), "0.00"),
        (-0.001, Some(2), "0.00"),
        (-0.0, None, "0"),
    ] {
        assert_eq!(price(value, decimals), text, "{value} with {decimals:?}");
    }
}

#[test]
fn a_change_has_two_decimals_and_a_sign_unless_it_rounds_to_nothing() {
    for (percent, text, trend) in [
        (5.0, "+5.00%", Trend::Up),
        (-75.0, "\u{2212}75.00%", Trend::Down),
        (1_234.5, "+1,234.50%", Trend::Up),
        (0.006, "+0.01%", Trend::Up),
        (0.004, "0.00%", Trend::Flat),
        (-0.004, "0.00%", Trend::Flat),
        (0.0, "0.00%", Trend::Flat),
    ] {
        assert_eq!(change(percent), (text.into(), trend), "{percent}");
    }
}

#[test]
fn a_size_shows_all_its_decimals() {
    let bitcoin = Some(1e-8);
    for (value, least, step, text) in [
        (0.05, 4, bitcoin, "0.0500"),
        (0.012_345_67, 4, bitcoin, "0.01234567"),
        (1_234.5, 4, bitcoin, "1,234.5000"),
        (2.0, 4, Some(1.0), "2"),
        (2_000_000.0, 4, Some(1.0), "2,000,000"),
        (0.25, 4, Some(0.01), "0.25"),
        // What adding up left.
        (0.1 + 0.2, 4, bitcoin, "0.3000"),
        (0.1 + 0.2, 4, None, "0.3000"),
        (100.0, 4, None, "100.0000"),
        (67_000.0, 0, Some(0.1), "67,000"),
        (67_000.5, 0, Some(0.1), "67,000.5"),
        (0.000_012_3, 0, None, "0.0000123"),
    ] {
        assert_eq!(exact(value, least, step), text, "{value} by {step:?}");
    }
}
