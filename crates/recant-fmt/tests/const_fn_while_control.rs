#![doc = "Canonical while and loop control formatting."]
use recant_fmt::format_str;

#[test]
fn while_control_format_and_idempotency() {
    let source = "edition \"2027\"\nconst fn f()->u32{let mut n:u32=0;while n<5{n+=1;if n==2{continue};match n{4=>{break},_=>{}}};for i in 0..2{if i==1{break};continue};n}\nout:u32\nfn main(){out+=f()}\n";
    let formatted = format_str(source).unwrap();
    for text in [
        "while n < 5 {",
        "      continue",
        "        break",
        "  for i in 0..2 {",
    ] {
        assert!(formatted.contains(text), "{text}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}

#[test]
fn showcase_format_is_canonical() {
    let source = include_str!("../../../spec/lang/ed2027/const_fn_while_control.rc");
    assert_eq!(format_str(source).unwrap(), source);
}
