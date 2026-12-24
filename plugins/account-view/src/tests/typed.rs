//! How a field reads what the user typed.

use crate::typed::{Counts, Text, Typed};

use Typed::{Empty, Number, Wrong};

fn read(text: &str) -> Typed {
    Typed::read(text, Counts::Coins)
}

#[test]
fn a_comma_is_read_as_it_can_only_be_meant() {
    let rows: [(&[&str], f64); 12] = [
        (&["0,05", "0,050", "0.05", ",05", ".05"], 0.05),
        (&["1,25", "1.25"], 1.25),
        (&["95400,5", "95400,500", "95.400,5", "95,400.5"], 95_400.5),
        (&["1,500.00", "1,500", "1500", "1,500.", "1.500,"], 1_500.0),
        (&["1.500"], 1.5),
        (&["96,631.9", "96.631,9"], 96_631.9),
        (
            &["1,250,000", "1.250.000", "1250000", "1250000,0"],
            1_250_000.0,
        ),
        (&["1.250,5", "1.250,500", "1,250.5"], 1_250.5),
        (&["12.345,678", "12,345.678", "12345,678"], 12_345.678),
        (&["012,345", "12.345"], 12.345),
        (&["1,234,567.25", "1.234.567,25"], 1_234_567.25),
        (&["0", "0,", "00", "0.0"], 0.0),
    ];
    for (texts, number) in rows {
        for text in texts {
            assert_eq!(read(text), Number(number), "{text}");
        }
    }
}

#[test]
fn what_could_be_a_mistake_is_no_number() {
    let texts = [
        "1,25,000",
        "1.250,5,0",
        "1,250,5",
        "1.250.5",
        "1 500",
        "1,,5",
        "1..5",
        "1.,5",
        "0,050,000",
        "0.050,5",
        ",500,000",
        "1250,000.5",
        "1.2.3",
        "1,2500,000",
        "-5",
        "\u{2212}5",
        "+5",
        ".",
        ",",
        "k",
        "1e5",
        "5m",
        "\u{221e}",
        "1kk",
        "k5",
        "\u{0665}",
        "$5",
        "5%",
        "x",
    ];
    for text in texts {
        assert_eq!(read(text), Wrong, "{text}");
    }
    assert_eq!(read(&"9".repeat(400)), Wrong, "past all numbers");
    assert_eq!([read(""), read("  ")], [Empty; 2]);
}

#[test]
fn a_k_is_thousands_and_what_stands_around_a_number_is_no_part_of_it() {
    for text in [
        "95k", "95K", " 95000\n", "95.0k", "95,0k", "0,095k", "0.0950k",
    ] {
        let number = if text.starts_with('0') {
            95.0
        } else {
            95_000.0
        };
        assert_eq!(read(text), Number(number), "{text}");
    }
    assert_eq!(read("1.1k"), Number(1_100.0));
}

#[test]
fn a_sign_belongs_to_what_the_field_counts() {
    let of = |counts, texts: [&str; 4]| texts.map(|text| Typed::read(text, counts));
    let money = of(Counts::Money("USD"), ["$1,500.5", "1500.5$", "$", "$1.5k"]);
    assert_eq!(
        money,
        [Number(1_500.5), Number(1_500.5), Empty, Number(1_500.0)]
    );
    let wrong = [Wrong; 4];
    assert_eq!(
        of(Counts::Money("USD"), ["\u{20ac}5", "5%", "$$5", "$5$"]),
        wrong
    );
    assert_eq!(of(Counts::Money("USDT"), ["$5", "5$", "5USDT", "$"]), wrong);
    assert_eq!(of(Counts::Percent, ["%5", "$5", "5%%", "%5%"]), wrong);
    let percent = of(Counts::Percent, ["5%", "33,3%", "5", "%"]);
    assert_eq!(percent, [Number(5.0), Number(33.3), Number(5.0), Empty]);
}

#[test]
fn only_a_number_above_nothing_is_one() {
    assert_eq!(Number(0.5).above_0(), Some(0.5));
    assert_eq!([Number(0.0), Wrong, Empty].map(Typed::above_0), [None; 3]);
}

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: usize) -> usize {
        let next = self.0.wrapping_mul(6_364_136_223_846_793_005);
        self.0 = next.wrapping_add(1_442_695_040_888_963);
        usize::try_from(self.0 >> 33).unwrap() % end
    }

    /// So many characters of `from`.
    fn text(&mut self, length: usize, from: &str) -> String {
        let letters: Vec<char> = from.chars().collect();
        (0..length)
            .map(|_| letters[self.below(letters.len())])
            .collect()
    }
}

/// `digits` in groups of three from the right.
fn grouped(digits: &str, sign: char) -> String {
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(sign);
        }
        text.push(digit);
    }
    text
}

#[test]
fn a_number_written_in_either_way_is_read_as_itself() {
    let mut either = 0;
    for seed in 0..20_000 {
        let mut dice = Dice(seed);
        let (length, decimals) = (dice.below(10), dice.below(9));
        let whole = format!("{}{}", dice.below(10), dice.text(length, "0123456789"));
        let whole = whole.trim_start_matches('0');
        let whole = if whole.is_empty() { "0" } else { whole };
        let decimals = dice.text(decimals, "0123456789");
        let number: f64 = format!("{whole}.{decimals}").parse().unwrap();
        for (thousands, point) in [(',', '.'), ('.', ',')] {
            for whole in [whole.to_owned(), grouped(whole, thousands)] {
                let mut text = whole;
                if !decimals.is_empty() {
                    text = format!("{text}{point}{decimals}");
                }
                // A comma or a point alone, with three digits after it.
                let mut parts = text.split([',', '.']);
                let first = parts.next().unwrap();
                let has_group = parts.next().is_some_and(|part| part.len() == 3);
                let could_be = has_group && parts.next().is_none() && first.len() <= 3;
                if could_be && !first.starts_with('0') && point == ',' {
                    either += 1;
                    let as_the_app = text.replace(',', "").parse().unwrap();
                    assert_eq!(read(&text), Number(as_the_app), "{text}");
                } else {
                    assert_eq!(read(&text), Number(number), "{text}");
                }
            }
        }
    }
    assert!(either > 200, "{either}");
}

/// What `text` can be with `point` before the decimals and `thousands` between groups.
fn meant(text: &str, (point, thousands): (char, char)) -> Option<f64> {
    let (whole, decimals) = text.split_once(point).unwrap_or((text, ""));
    let digits = whole.replace(thousands, "");
    let is_digits = |text: &str| text.chars().all(|digit| digit.is_ascii_digit());
    let is_plain = whole == digits;
    let is_grouped = !digits.starts_with('0') && whole == grouped(&digits, thousands);
    let is_number = is_digits(&digits) && is_digits(decimals) && (is_plain || is_grouped);
    // Without a digit it doesn't parse.
    is_number.then(|| format!("{digits}.{decimals}").parse().ok())?
}

#[test]
fn any_text_is_read_by_the_rules_or_not_at_all() {
    let mut seen = [0; 3];
    for seed in 0..200_000 {
        let mut dice = Dice(seed);
        let length = 1 + dice.below(10);
        let text = dice.text(length, "00123456789,,,...");
        let meant = [('.', ','), (',', '.')].map(|signs| meant(&text, signs));
        let expected = match meant {
            // As the app writes numbers, if it could be either.
            [Some(number), _] | [None, Some(number)] => Number(number),
            [None, None] => Wrong,
        };
        assert_eq!(read(&text), expected, "{text}");
        seen[meant.iter().flatten().count()] += 1;
    }
    assert!(seen.iter().all(|&count| count > 2_000), "{seen:?}");
}

/// Settles `text` as a field for money that writes two decimals.
fn settle(text: &mut Text) -> bool {
    text.settle(Counts::Money("USD"), |number| {
        crate::numbers::amount(number, "USD")
    })
}

#[test]
fn a_comma_that_the_user_typed_is_written_out_before_it_counts() {
    for (typed, written) in [
        ("1,500", "1,500.00"),
        ("0,05", "0.05"),
        ("1.250.000", "1,250,000.00"),
        ("1.250,5", "1,250.50"),
        ("95k", "95,000.00"),
        ("1.5K", "1,500.00"),
        // Somebody may write 1500, 95400 and 999999 so.
        ("1.500", "1.50"),
        ("95.400", "95.40"),
        (" $999.999", "1,000.00"),
        // It is so already, but pasted, and may be meant in the other way.
        ("1,500.00", "1,500.00"),
    ] {
        let mut text = Text::from(typed);
        assert!(settle(&mut text), "{typed}");
        assert_eq!(text, Text::written(written));
        assert!(!settle(&mut text), "it wrote {written} itself");
        assert_eq!(text.as_str(), written);
    }
    for typed in [
        "1500", "1.50", "1.5000", "1500.000", "0.050", "01.500", ".500", "0.05", "$5", "", "x",
    ] {
        assert!(!settle(&mut Text::typed(typed)), "{typed}");
    }
    assert!(settle(&mut Text::from("0.057")), "it is another number now");
}

#[test]
fn a_point_before_three_digits_is_sure_where_the_field_writes_it_so() {
    let is_held = |typed: &str, decimals: usize, counts| {
        let mut text = Text::typed(typed);
        let is_held = text.settle(counts, |number| format!("{number:.decimals$}"));
        let number = Typed::read(typed, counts);
        assert_eq!(Typed::read(text.as_str(), counts), number, "{typed}");
        is_held
    };
    let price = Counts::Money("USD");
    for typed in ["1.234", "$1.234", " 95.400 ", "999.999", "0.125", "0.120"] {
        assert!(!is_held(typed, 3, price), "{typed}");
    }
    for typed in ["1.500", "95.400", "$95.400", "120.500"] {
        assert!(is_held(typed, 1, price), "{typed}");
        assert!(is_held(typed, 4, price), "{typed}");
    }
    assert!(is_held("12.500%", 1, Counts::Percent));
    assert!(!is_held("0.120", 2, price));
    // It says so also where it can't be written out.
    let mut text = Text::typed("1.500");
    assert!(text.settle(price, |_| "?".to_owned()));
    assert_eq!(text, Text::typed("1.500"));
}

#[test]
fn a_text_that_is_no_number_stays() {
    for typed in ["x", "", "1,,5", "9,54,0"] {
        let mut text = Text::from(typed);
        assert!(!settle(&mut text), "{typed}");
        assert_eq!(text, Text::typed(typed));
    }
    // A number that can't be written out is never seen as it was read.
    let mut text = Text::from("1,000,000,000,000,000");
    assert!(settle(&mut text));
    assert_eq!(text, Text::typed("1,000,000,000,000,000"));
}

#[test]
fn a_text_is_the_fields_own_until_it_changes() {
    let mut text = Text::written("1,500.00");
    text.edit("1,500.00");
    assert!(!settle(&mut text), "a key that changes nothing");
    text.edit("1,500.0");
    text.edit("1,500.00");
    assert!(settle(&mut text));
}
