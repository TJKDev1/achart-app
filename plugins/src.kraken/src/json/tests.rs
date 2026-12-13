use super::{Json, Reader, decimal, quote};

#[test]
fn it_reads_every_kind_of_value() {
    let value = Json::parse(r#" {"a": [1, -2.5e3, "x", true, false, null], "b": {}} "#).unwrap();
    let items = value.get("a").and_then(Json::items).unwrap();
    assert_eq!(items.len(), 6);
    assert_eq!(items[0].as_i64(), Some(1));
    assert_eq!(items[1].as_decimal(), Some(-2500.0));
    assert_eq!(items[2].as_str(), Some("x"));
    assert_eq!(items[3].as_bool(), Some(true));
    assert_eq!(items[4].as_bool(), Some(false));
    assert_eq!(items[5], Json::Null);
    assert_eq!(value.get("b"), Some(&Json::Object(Vec::new())));
    assert_eq!(value.get("c"), None, "a missing member");
}

#[test]
fn it_reads_escapes() {
    let value = Json::parse(r#""a\"b\\c\/d\n\u00e9\ud83d\ude00""#).unwrap();
    assert_eq!(value.as_str(), Some("a\"b\\c/d\n\u{e9}\u{1f600}"));
    let value = Json::parse(r#""\b\f\r\t and spaces""#).unwrap();
    assert_eq!(value.as_str(), Some("\u{8}\u{c}\r\t and spaces"));
}

#[test]
fn it_refuses_what_isnt_json() {
    let cases = [
        "",
        "[1,]",
        "{\"a\" 1}",
        "{1: 2}",
        "[1] 2",
        "\"open",
        "nul",
        "01",
        "1.",
        ".5",
        "+1",
        "1e",
        "NaN",
        "\"\\x\"",
        "\"\\ud83d\"",
        "\"\u{1}\"",
    ];
    for case in cases {
        assert!(Json::parse(case).is_err(), "{case:?} is refused");
    }
}

#[test]
fn it_refuses_a_document_nested_too_deep() {
    let deep = format!("{}{}", "[".repeat(40), "]".repeat(40));
    let error = Json::parse(&deep).unwrap_err();
    assert_eq!(error.problem, "arrays and objects nested too deep");
    let shallow = format!("{}{}", "[".repeat(10), "]".repeat(10));
    assert!(Json::parse(&shallow).is_ok(), "ten deep is fine");
}

#[test]
fn a_decimal_is_the_nearest_f64() {
    assert_eq!(decimal("68925.4"), Some(68925.4));
    assert_eq!(decimal("0.000000390"), Some(3.9e-7));
    assert_eq!(decimal("167.44154039"), Some(167.441_540_39));
    assert_eq!(decimal("-0"), Some(-0.0));
    assert_eq!(decimal("1E+2"), Some(100.0));
    // Fifteen significant digits print back the same.
    let fifteen = "12345.6789012345";
    assert_eq!(
        decimal(fifteen).map(|value| format!("{value}")),
        Some(fifteen.into())
    );
    for refused in ["inf", "NaN", "+1", "1e400", "", "1,5", " 1"] {
        assert_eq!(decimal(refused), None, "{refused:?} is refused");
    }
}

#[test]
fn quote_writes_a_string_json_reads_back() {
    for text in ["BTC/USD", "a\"b", "back\\slash", "tab\there", "\u{1}", "é"] {
        let quoted = quote(text);
        assert_eq!(
            Json::parse(&quoted).unwrap().as_str(),
            Some(text),
            "{quoted}"
        );
    }
}

#[test]
fn a_reader_walks_members_and_skips_what_it_doesnt_read() {
    let text =
        r#"{"skip": {"deep": [1, {"x": "y\"z"}, null]}, "ws\u006eame": "XBT/USD", "n": -1.5}"#;
    let mut reader = Reader::new(text);
    let mut seen = Vec::new();
    reader
        .members(|reader, name| {
            seen.push(name.to_owned());
            if name == "wsname" {
                assert_eq!(reader.value()?.as_str(), Some("XBT/USD"));
                Ok(())
            } else {
                reader.skip()
            }
        })
        .unwrap();
    reader.finish().unwrap();
    assert_eq!(
        seen,
        ["skip", "wsname", "n"],
        "an escaped name reads as its text"
    );
}

#[test]
fn skipping_still_checks_the_document() {
    for text in [
        r#"{"a": [1,]}"#,
        r#"{"a": "open}"#,
        r#"{"a": 01}"#,
        r#"{"a": nul}"#,
    ] {
        let mut reader = Reader::new(text);
        assert!(
            reader.members(|reader, _name| reader.skip()).is_err(),
            "{text:?} is refused"
        );
    }
    let mut reader = Reader::new("[1, 2]");
    assert!(
        reader.members(|reader, _name| reader.skip()).is_err(),
        "an array isn't an object"
    );
    let mut reader = Reader::new("{} {}");
    reader.members(|reader, _name| reader.skip()).unwrap();
    assert!(reader.finish().is_err(), "text after the value");
}

#[test]
fn an_error_says_what_and_where() {
    let error = Json::parse("[1, 01]").unwrap_err();
    assert_eq!(error.to_string(), "a malformed number at byte 4");
    let error = Json::parse(r#"{"a": "b" "c"}"#).unwrap_err();
    assert_eq!(
        error.to_string(),
        "a member not followed by `,` or `}` at byte 10"
    );
}

#[test]
fn quote_escapes_only_what_json_needs() {
    assert_eq!(quote("a b"), r#""a b""#, "a space stays");
    assert_eq!(quote("\u{1f}"), r#""\u001f""#);
    assert_eq!(quote("x\ny"), r#""x\ny""#);
}
