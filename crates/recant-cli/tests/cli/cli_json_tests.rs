use crate::cli_json::{parse, parse_lines, parse_record_sep, try_parse};

#[test]
fn cli_json_parses_rfc8259_values_ndjson_and_records() {
    let v =
        parse(r#"{"a":1,"b":-2.5e1,"c":true,"d":null,"e":"x\n\u0041\uD83D\uDE00","f":[false,0]}"#);
    assert_eq!(v.keys(), ["a", "b", "c", "d", "e", "f"]);
    assert_eq!(v.field("a").as_i64(), 1);
    assert!((v.field("b").as_f64() + 25.0).abs() < 1e-12);
    assert!(v.field("c").as_bool());
    assert!(v.field("d").is_null());
    assert_eq!(v.field("d").as_opt_str(), None);
    assert_eq!(v.field("e").as_str(), "x\nA\u{1F600}");
    assert_eq!(v.field("e").as_opt_str(), Some("x\nA\u{1F600}"));
    assert_eq!(v.field("f").as_arr().len(), 2);
    assert!(!v.field("f").as_arr()[0].as_bool());
    assert_eq!(v.field("f").as_arr()[1].as_i64(), 0);
    assert_eq!(v.as_obj().len(), 6);
    assert!(v.get("missing").is_none());
    assert!(parse("[]").as_arr().is_empty());
    assert!(parse("{}").as_obj().is_empty());
    assert_eq!(parse("\"\"").as_str(), "");

    let lines = parse_lines("{\"k\":1}\n\n{\"k\":2}\n");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].field("k").as_i64(), 1);
    assert_eq!(lines[1].field("k").as_i64(), 2);

    assert!(parse_record_sep("").is_empty());
    let recs = parse_record_sep("{\"n\":3}\x1e{\"n\":4}");
    assert_eq!(recs.len(), 2);
    assert_eq!(recs[0].field("n").as_i64(), 3);
    assert_eq!(recs[1].field("n").as_i64(), 4);
}

#[test]
fn cli_json_rejects_malformed_and_nonstandard_inputs() {
    for bad in [
        "",
        "   ",
        "NaN",
        "Infinity",
        "-Infinity",
        "{\"a\":1} trailing",
        "1 2",
        "[1,]",
        "{\"a\":1,}",
        "01",
        "-01",
        "1.",
        "1e",
        "\"line\nbreak\"",
        "\"ctrl\x01\"",
        "\"\\q\"",
        "\"\\uD800\"",
        "\"\\uDC00\"",
        "\"\\uD800\\u0041\"",
        "\"\\u+041\"",
        "'single'",
        "tru",
        "\x0c1",
    ] {
        assert!(try_parse(bad).is_err(), "must reject {bad:?}");
    }
}
