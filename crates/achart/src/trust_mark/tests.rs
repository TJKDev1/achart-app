use std::fs;
use std::path::Path;

use achart_desktop::TrustMark;
use achart_draw::Color;

use super::{
    FILE_NAME, MAX_FILE_BYTES, encode_toml, format_hex_color, load, parse_hex_color, parse_toml,
    path_in, save, strip_comment,
};
use crate::test_support::empty_folder;

#[test]
fn path_and_hex_color_format_and_parse() {
    assert_eq!(
        path_in(Path::new("/data")),
        Path::new("/data").join(FILE_NAME)
    );
    assert_eq!(format_hex_color(Color::rgb(11, 114, 133)), "#0B7285");
    assert_eq!(
        parse_hex_color(" #0b7285 ").unwrap(),
        Color::rgb(11, 114, 133)
    );
}

#[test]
fn toml_round_trips_unicode_and_escaped_symbols() {
    for (label, symbol, color) in [
        ("diamond", "◆", Color::rgb(11, 114, 133)),
        // Backslash then quote to exercise TOML basic-string escaping.
        ("backslash and quote", "A\\\"", Color::rgb(201, 42, 42)),
        ("monogram", "AC", Color::rgb(0, 255, 16)),
    ] {
        let mark = TrustMark::new(symbol, color).unwrap();
        let decoded = parse_toml(&encode_toml(&mark)).unwrap();
        assert_eq!(decoded, mark, "{label}");
    }
}

#[test]
fn parse_toml_accepts_comments_and_unicode_escapes() {
    let text = "\
        # comment with \"quotes\"\n\
        version = 1 # inline comment\n\
        symbol = \"\\u25C6\\U00002605\"\n\
        color = \"#1234AB\" # colour comment\n";
    let parsed = parse_toml(text).unwrap();
    assert_eq!(parsed.symbol(), "◆★");
    assert_eq!(parsed.color(), Color::rgb(0x12, 0x34, 0xAB));

    // Escaped quote inside a string keeps `#` inside the string; bare `\` outside quotes doesn't.
    assert_eq!(
        strip_comment("symbol = \"A\\\"#B\" # end"),
        "symbol = \"A\\\"#B\" "
    );
    assert_eq!(strip_comment("x = \\\"#\" # end"), "x = \\\"#\" ");
}

#[test]
fn parse_hex_color_rejects_malformed_strings() {
    for (case, input, expected) in [
        ("missing hash", "0B7285", "start with `#`"),
        ("short", "#0B72", "six hex digits"),
        ("alpha", "#0B7285FF", "six hex digits"),
        ("non-ascii", "#0B72◆", "six hex digits"),
        ("bad digit", "#0B72ZZ", "six hex digits"),
    ] {
        let error = parse_hex_color(input).unwrap_err();
        assert!(
            error.contains(expected),
            "{case}: expected {expected:?} in {error:?}"
        );
    }
}

fn assert_parse_errors(cases: &[(&str, String, &str)]) {
    for (case, input, expected) in cases {
        let error = parse_toml(input).unwrap_err();
        assert!(
            error.contains(expected),
            "{case}: expected {expected:?} in {error:?}"
        );
    }
}

#[test]
fn parse_toml_rejects_missing_unknown_and_duplicate_fields() {
    let valid = "version = 1\nsymbol = \"◆\"\ncolor = \"#0B7285\"";
    assert_parse_errors(&[
        (
            "no equals",
            "version 1".into(),
            "line 1: expected `key = value`",
        ),
        (
            "unknown key",
            "version = 1\nextra = \"x\"\nsymbol = \"◆\"\ncolor = \"#0B7285\"".into(),
            "line 2: unknown key `extra`",
        ),
        (
            "missing version",
            "symbol = \"◆\"\ncolor = \"#0B7285\"".into(),
            "missing `version`",
        ),
        (
            "missing symbol",
            "version = 1\ncolor = \"#0B7285\"".into(),
            "missing `symbol`",
        ),
        (
            "missing color",
            "version = 1\nsymbol = \"◆\"".into(),
            "missing `color`",
        ),
        (
            "bad version",
            "version = x\nsymbol = \"◆\"\ncolor = \"#0B7285\"".into(),
            "invalid `version`",
        ),
        (
            "future version",
            "version = 2\nsymbol = \"◆\"\ncolor = \"#0B7285\"".into(),
            "unsupported trust mark version 2",
        ),
        (
            "dup version",
            format!("version = 1\n{valid}"),
            "duplicate `version`",
        ),
        (
            "dup symbol",
            format!("symbol = \"★\"\n{valid}"),
            "duplicate `symbol`",
        ),
        (
            "dup color",
            format!("color = \"#112233\"\n{valid}"),
            "duplicate `color`",
        ),
    ]);
}

#[test]
fn parse_toml_rejects_invalid_string_escapes_and_symbols() {
    let with_symbol = |raw: &str| format!("version = 1\nsymbol = {raw}\ncolor = \"#0B7285\"");
    assert_parse_errors(&[
        ("unquoted", with_symbol("◆"), "quoted string"),
        ("inner quote", with_symbol("\"a\"b\""), "unescaped quote"),
        ("bad escape", with_symbol("\"\\n\""), "unsupported escape"),
        (
            "trailing slash",
            with_symbol("\"a\\\""),
            "trailing backslash",
        ),
        (
            "short unicode",
            with_symbol("\"\\u12\""),
            "truncated unicode",
        ),
        (
            "bad unicode hex",
            with_symbol("\"\\uZZZZ\""),
            "invalid unicode escape",
        ),
        (
            "surrogate",
            with_symbol("\"\\uD800\""),
            "invalid unicode scalar",
        ),
        ("empty symbol", with_symbol("\"\""), "visible character"),
    ]);
}

#[test]
fn load_and_save_create_overwrite_and_reject_bad_files() {
    let dir = empty_folder("trust-mark-io");
    let nested = dir.join("nested");
    let path = path_in(&nested);
    assert_eq!(load(&path).unwrap(), None, "missing file returns None");

    let first = TrustMark::new("★", Color::rgb(201, 42, 42)).unwrap();
    save(&path, &first).unwrap();
    assert_eq!(load(&path).unwrap(), Some(first));
    let entries: Vec<_> = fs::read_dir(&nested)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, [FILE_NAME], "no temporary file remains beside it");

    // Replacing an existing or corrupt trust-mark.toml succeeds on every platform (including Windows).
    fs::write(&path, "corrupt").unwrap();
    assert!(load(&path).is_err());
    let second = TrustMark::new("◆", Color::rgb(11, 114, 133)).unwrap();
    save(&path, &second).unwrap();
    assert_eq!(load(&path).unwrap().as_ref(), Some(&second));

    // A file padded to exactly MAX_FILE_BYTES loads; one byte larger is rejected.
    let mut at_limit = encode_toml(&second);
    let max_bytes = usize::try_from(MAX_FILE_BYTES).unwrap();
    at_limit.push('#');
    at_limit.extend(std::iter::repeat_n('x', max_bytes - at_limit.len()));
    assert_eq!(at_limit.len(), max_bytes);
    fs::write(&path, &at_limit).unwrap();
    assert_eq!(load(&path).unwrap().as_ref(), Some(&second));

    fs::write(&path, vec![b'a'; max_bytes + 1]).unwrap();
    assert!(load(&path).unwrap_err().contains("larger than"));

    fs::write(&path, [0xFF, 0xFE]).unwrap();
    assert!(load(&path).unwrap_err().contains("UTF-8"));

    #[cfg(unix)]
    {
        // Opening a path beneath a regular file fails at `File::open` with ENOTDIR (not NotFound);
        // on Windows the `dir_as_file` check below exercises the same `File::open` error branch.
        assert!(load(&path.join("child.toml")).is_err());
    }

    let dir_as_file = dir.join("is-a-folder");
    fs::create_dir(&dir_as_file).unwrap();
    assert!(load(&dir_as_file).is_err());
    assert!(save(&dir_as_file, &second).is_err());
}
