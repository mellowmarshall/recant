#![doc = "Pattern formatting through the parser and formatter."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn pattern_matching_formatting() {
    let source = r#"edition "2027"
enum S { A, B(u32), C { x:u32,y:u32 } }
s:S
states:[S;2]
out:u32
fn main(){if let S::B(v)=states[0]{out+=v}else if let S::C{x,..}=s{out+=x}else if out==0{}else{}
match states[1]{S::A|S::B(_)=>{},S::C{..}=>{}}}
"#;
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert!(
        formatted.contains("if let S::B(v) = states[0] {\n"),
        "{formatted}"
    );
    assert!(
        formatted.contains("} else if let S::C { x, .. } = s {"),
        "{formatted}"
    );
    assert!(formatted.contains("S::A | S::B(_) => {}"), "{formatted}");
    assert!(formatted.contains("S::C { .. } => {}"), "{formatted}");
    assert_eq!(
        parse_checked(source).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}
