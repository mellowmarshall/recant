#![doc = "Formatter coverage of reversible arithmetic and branch tokens."]

#[test]
fn formats_and_reparses_pebbled_and_extended_expressions() {
    let src = "a b o\nprocedure main\nwith if a then a-=1 fi do o^=(a%$b)<<b+1 end";
    let fmt = recant_fmt::format_str(src).unwrap();
    assert_eq!(recant_fmt::format_str(&fmt).unwrap(), fmt);
    assert!(fmt.contains("(a %$ b) << b + 1"), "{fmt}");
    assert_eq!(
        recant_syntax::parse(src).unwrap().unspanned(),
        recant_syntax::parse(&fmt).unwrap().unspanned(),
    );
}
