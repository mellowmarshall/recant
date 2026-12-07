#![doc = "Associated constant function formatting."]
use recant_fmt::format_str;

#[test]
fn const_impl_fn_layout_and_idempotency() {
    let source = include_str!("../../../spec/lang/ed2027/const_impl_fn_showcase.rc");
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert!(
        formatted.contains("  const fn shifted(mut self, dx: u32) -> Self {\n    self.x += dx"),
        "{formatted}"
    );
    assert!(
        formatted.contains("Point::new(3, 4).shifted(1).norm2()"),
        "{formatted}"
    );
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
