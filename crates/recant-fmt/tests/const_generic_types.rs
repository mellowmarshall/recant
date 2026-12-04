#![doc = "Formatting complete const generic type programs."]
#[test]
fn const_generic_types_format_idempotently() {
    let src = include_str!("../../../spec/lang/ed2027/const_generic_types.rc");
    let formatted = recant_fmt::format_str(src).unwrap();
    assert_eq!(recant_fmt::format_str(&formatted).unwrap(), formatted);
    for text in [
        "struct Ring<const N: u32>",
        "impl<const N: u32> Ring<N>",
        "Ring<4>",
        "Ring::<4>::repeat::<2>",
    ] {
        assert!(formatted.contains(text), "{formatted}");
    }
}
