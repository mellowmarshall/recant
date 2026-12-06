#![doc = "Expression match formatting through the formatter API."]
use recant_fmt::format_str;

#[test]
fn expression_match_formatting_and_idempotency() {
    for (decls, expression, expected) in [
        ("x:u32", "x&3", "x & 3"),
        ("x:u32", "(x>>2)&3", "(x >> 2) & 3"),
        ("x:u8", "x as u32", "x as u32"),
        ("a:[u32;2]\ni:u32", "a [ i ]&1", "a[i] & 1"),
        (
            "const fn f(x:u32)->u32{return x+1}\nx:u32",
            "f ( 2 )+x",
            "f(2) + x",
        ),
    ] {
        let source = format!(
            "edition \"2027\"\n{decls}\nfn main(){{match {expression}{{0=>{{}},_=>{{}}}}}}"
        );
        let formatted = format_str(&source).unwrap();
        assert!(
            formatted.contains(&format!("match {expected} {{")),
            "{formatted}"
        );
        assert_eq!(format_str(&formatted).unwrap(), formatted);
        assert_eq!(
            recant_syntax::parse_checked(&source).unwrap().unspanned(),
            recant_syntax::parse_checked(&formatted)
                .unwrap()
                .unspanned()
        );
    }
}
