#![doc = "Compile-time assertion source and tool checks."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn const_assert_format_and_idempotency() {
    let source = "edition \"2027\"\nconst assert f(N)==2,\"table\";const assert true\nconst N=2\nconst fn f(n:u32)->u32{assert n>0,\"positive\";assert true;if false{assert false};n}\nfn main(){}";
    let formatted = format_str(source).unwrap();
    for text in [
        "const assert f(N) == 2, \"table\"",
        "const assert true",
        "  assert n > 0, \"positive\"",
        "  assert true",
    ] {
        assert!(formatted.contains(text), "{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(source).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}
