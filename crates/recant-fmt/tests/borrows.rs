#![doc = "Source formatting of borrow qualifiers."]

#[test]
fn formats_borrow_qualifiers_without_changing_bitwise_and() {
    let source = "u32 x\nsecret u32 key\nu32 out
        procedure p(& u32 a, & mut u32 b, & secret u32 k, secret & u32 q)
          b^=a&7
        procedure main call p(& x,& mut out,& key,& key); uncall p(x, out, key, key)";
    let formatted = recant_fmt::format_str(source).unwrap();
    assert!(formatted.contains("p(&u32 a, &mut u32 b, &secret u32 k, secret &u32 q)"));
    assert!(formatted.contains("b ^= a & 7"));
    assert!(formatted.contains("call p(&x, &mut out, &key, &key)"));
    assert_eq!(recant_fmt::format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned(),
    );
}
