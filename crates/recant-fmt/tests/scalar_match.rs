#![doc = "Scalar pattern formatting through the formatter API."]
use recant_fmt::format_str;

#[test]
fn scalar_match_formatting_is_canonical_and_idempotent() {
    let source = "edition \"2027\"\nconst K=3\nx:i64\nfn main(){match x{-10 ..= -1=>{},0|K=>{},'a' .. 'z'=>{},_=>{}}}";
    let formatted = format_str(source).unwrap();
    for pattern in ["-10..=-1 =>", "0 | K =>", "'a'..'z' =>", "_ =>"] {
        assert!(formatted.contains(pattern), "{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
