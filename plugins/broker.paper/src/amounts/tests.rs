//! Tests of the steps, the fee and the slippage.
#![expect(clippy::float_cmp, reason = "amounts on a step are exact")]

use super::{Costs, MAX_STEPS, Market, Round, Side, part_of, value};

#[test]
fn a_decimal_number_is_its_own_step_however_it_rounds() {
    for decimals in [0, 2, 5, 8, 12] {
        let market = Market::new(decimals, 0, None).unwrap();
        for steps in [
            1,
            3,
            7,
            29,
            57,
            113,
            1_005,
            114_199,
            9_999_999,
            123_456_789_012_345,
        ] {
            let price = market.price(steps);
            // As a source reads it.
            let read: f64 = format!("{price}").parse().unwrap();
            for round in [Round::Down, Round::Up] {
                assert_eq!(market.price_steps(read, round), Some(steps), "{price}");
            }
        }
    }
}

#[test]
fn an_amount_between_two_steps_goes_the_way_it_is_told() {
    let market = Market::new(2, 3, None).unwrap();
    for (price, down, up) in [
        (1.001, 100, 101),
        (1.009, 100, 101),
        (99.995, 9_999, 10_000),
    ] {
        assert_eq!(market.price_steps(price, Round::Down), Some(down));
        assert_eq!(market.price_steps(price, Round::Up), Some(up));
    }
    assert_eq!(market.size_steps(0.001_999), Some(1));
    assert_eq!(market.size_steps(0.0), Some(0));
}

#[test]
fn an_amount_that_cannot_be_counted_is_none() {
    let market = Market::new(2, 0, None).unwrap();
    let most = market.price(MAX_STEPS);
    assert_eq!(market.price_steps(most, Round::Up), Some(MAX_STEPS));
    for price in [f64::NAN, f64::INFINITY, -1.0, 0.0, most + 1.0, 1e300] {
        assert_eq!(market.price_steps(price, Round::Up), None, "{price}");
    }
    assert_eq!(market.price_steps(0.004, Round::Down), None, "under a step");
    assert_eq!(market.size_steps(-1.0), None);
}

#[test]
fn a_market_has_decimals_it_can_count_with_and_a_smallest_order() {
    assert!(Market::new(12, 12, None).is_some());
    assert!(Market::new(13, 0, None).is_none());
    assert!(Market::new(0, 13, None).is_none());
    assert!(Market::new(0, 0, Some(f64::NAN)).is_none());
    let smallest = |size| Market::new(2, 3, size).unwrap().smallest();
    assert_eq!(
        [None, Some(0.0), Some(0.01), Some(0.0101)].map(smallest),
        [1, 1, 10, 11]
    );
}

#[test]
fn a_balance_is_exact() {
    let market = Market::new(5, 8, None).unwrap();
    let unit = 10_i128.pow(13);
    assert_eq!(market.balance(10_000.0), Some(10_000 * unit));
    assert_eq!(market.balance(1e12), Some(10_i128.pow(12) * unit));
    assert_eq!(market.balance(0.25), Some(unit / 4));
    assert_eq!(market.balance(1_000.5), Some(1_000 * unit + unit / 2));
    assert_eq!(market.balance(0.0), Some(0));
    for balance in [-0.01, 1.01e12, f64::NAN, f64::INFINITY] {
        assert_eq!(market.balance(balance), None, "{balance}");
    }
    assert_eq!(market.cash(unit / 4), 0.25);
}

#[test]
fn costs_are_parts_of_a_whole() {
    assert!(Costs::new(999_999, 999_999).is_some());
    assert!(Costs::new(1_000_000, 0).is_none());
    assert!(Costs::new(0, 1_000_000).is_none());
}

#[test]
fn a_fee_rounds_up_and_stays_under_what_was_traded() {
    let fee = |millionths, value| Costs::new(millionths, 0).unwrap().fee_on(value);
    assert_eq!(fee(2_600, 1_000_000), 2_600);
    assert_eq!(fee(2_600, 1_000_001), 2_601);
    assert_eq!(fee(1, 1), 1);
    assert_eq!(fee(0, 1_000_000), 0);
    let largest = value(MAX_STEPS, MAX_STEPS);
    assert!(fee(999_999, largest) < largest, "without an overflow");
}

#[test]
fn slippage_is_against_the_user_and_leaves_a_price() {
    let slipped = |millionths, price, side| Costs::new(0, millionths).unwrap().slipped(price, side);
    assert_eq!(slipped(1_000, 10_000, Side::Buy), 10_010);
    assert_eq!(slipped(1_000, 10_000, Side::Sell), 9_990);
    assert_eq!(slipped(1, 10_000, Side::Buy), 10_001, "by a step at least");
    assert_eq!(slipped(0, 10_000, Side::Sell), 10_000);
    assert_eq!(slipped(1, 1, Side::Sell), 1);
    assert_eq!(slipped(999_999, MAX_STEPS, Side::Buy), MAX_STEPS);
}

#[test]
fn a_signed_nothing_is_plain_zero() {
    assert!(Side::Sell.signed(0.0).is_sign_positive());
    assert_eq!((Side::Buy.signed(2.0), Side::Sell.signed(2.0)), (2.0, -2.0));
}

#[test]
fn what_a_part_cost_rounds_to_the_nearest_step() {
    assert_eq!(part_of((100, 3), 3), 100);
    assert_eq!(part_of((100, 3), 2), 67);
    assert_eq!(part_of((100, 3), 1), 33);
    assert_eq!(part_of((100, 3), 0), 0);
    // 1.6 and 0.8 round up, 2.4 rounds down.
    assert_eq!([2, 1, 3].map(|held| part_of((4, 5), held)), [2, 1, 2]);
    // As large as an account can be.
    let paid = value(MAX_STEPS, MAX_STEPS);
    assert_eq!(part_of((paid, MAX_STEPS), 7), value(MAX_STEPS, 7));
    assert_eq!(
        part_of((paid - 1, MAX_STEPS), MAX_STEPS - 1),
        paid - value(MAX_STEPS, 1) - 1
    );
}
