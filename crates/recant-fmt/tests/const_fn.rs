#![doc = "Compile-time function formatting round trips."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn const_fn_formatting() {
    let source = "edition \"2027\"\nconst fn f(n:u32,)->u32{let mut a:u32=0;for i in 0..=n{a+=i};if a==0{return 7}else if a==1{a^=1}else{a-=1};a}\nconst T:[[u32;2];2]=[[f(r+c) for c in 0..2] for r in 0..2]\nx:u32\nfn main(){x^=T[1][1]}";
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert!(
        formatted.contains("const fn f(n: u32,) -> u32 {"),
        "{formatted}"
    );
    assert!(
        formatted.contains("for i in 0..=n {\n    a += i"),
        "{formatted}"
    );
    assert!(
        formatted.contains("[f(r + c) for c in 0..2]"),
        "{formatted}"
    );
    assert_eq!(
        parse_checked(source).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}
