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

#[test]
fn formats_enum_patterns_and_quoted_bytes_without_changing_value() {
    let src = r#"
enum Mode {
 Idle, Value(u64),
}
enum Mode state
u64 x
const LABEL=b"two  words\""
procedure main
match state{Mode::Idle=>{x+=' '},Mode::Value(value)=>{x+=value;value^=LABEL[0]},}
"#;
    let formatted = recant_fmt::format_str(src).unwrap();
    assert!(
        formatted.contains("Mode::Value(value) => {\n"),
        "{formatted}"
    );
    assert!(formatted.contains(r#"b"two  words\"""#), "{formatted}");
    assert_eq!(recant_fmt::format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(src).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned(),
    );
}
