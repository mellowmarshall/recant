#![doc = "Composite swaps, array lengths, and associated constants."]
use recant_fmt::format_str;

#[test]
fn swaps_len_format_round_trip() {
    let source = include_str!("../../../spec/lang/ed2027/swaps_len_assoc_consts.rc");
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    for needle in [
        "  const DIMS = 2",
        "Self::CAPACITY",
        "Ring::<4>::CAPACITY",
        "len(self.buf)",
        "pts[1] <=> pts[1]",
    ] {
        assert!(formatted.contains(needle), "{formatted}");
    }
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
