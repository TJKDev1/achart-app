use super::{colour_number, next_colour};

#[test]
fn a_line_takes_the_colour_the_fewest_others_use() {
    let cases: [(&[usize], usize); 6] = [
        (&[], 1),
        (&[1], 2),
        (&[2], 1),
        (&[1, 2, 4], 3),
        (&[1, 2, 3, 4, 5, 6, 7], 8),
        (&[1, 2, 3, 4, 5, 6, 7, 8, 1], 2),
    ];
    for (used, expected) in cases {
        assert_eq!(next_colour(used), expected, "{used:?}");
    }
}

#[test]
fn only_the_themes_series_colours_have_a_number() {
    let cases = [
        ("{color.line}", Some(1)),
        ("{color.series-1}", Some(1)),
        ("{color.series-8}", Some(8)),
        ("{color.series-0}", None),
        ("{color.series-9}", None),
        ("{color.series-2", None),
        ("{color.up}", None),
        ("#112233", None),
    ];
    for (setting, expected) in cases {
        assert_eq!(colour_number(setting), expected, "{setting}");
    }
}
