#![doc = "Record array source examples through the language toolchain."]

#[test]
fn record_array_example_formats_idempotently_without_changing_lowering() {
    let source = include_str!("../../../spec/lang/ed2027/record_arrays.rc");
    let formatted = recant_fmt::format_str(source).unwrap();
    assert_eq!(recant_fmt::format_str(&formatted).unwrap(), formatted);
    for spelling in ["[Point; N]", "pts[index].x += 5", "pt <=> pts[index]"] {
        assert!(formatted.contains(spelling), "{spelling}: {formatted}");
    }
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
