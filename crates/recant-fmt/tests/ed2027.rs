#![doc = "Edition 2027 formatting and checked round trips."]

use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn modern_formatting_is_idempotent_and_preserves_comments_and_meaning() {
    let source = r#"//! Preserve module docs.
edition "2027"; const N=2
a:[u32;N]
x:u32
y:u32
fn add(n:&u32,v:&mut u32){v+=n}
fn main(){for i in 0..N{cant add(&y,&mut x);recant add(&y,&mut x)}
if x==0{ // a comment in the block
skip
}else if x==1{}else{a[0]+=1
};}
"#;
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert!(formatted.contains("a: [u32; N]"), "{formatted}");
    assert!(
        formatted.contains("fn add(n: &u32, v: &mut u32) {"),
        "{formatted}"
    );
    assert!(
        formatted.contains("for i in 0..N {\n    cant add(&y, &mut x);\n"),
        "{formatted}"
    );
    assert!(
        formatted.contains("} else if x == 1 {} else {"),
        "{formatted}"
    );
    assert!(
        formatted.contains("// a comment in the block"),
        "{formatted}"
    );
    assert_eq!(
        parse_checked(source).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}
