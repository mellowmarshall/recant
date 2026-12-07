#![doc = "Constant struct shorthand, updates, and compound assignment formatting."]
use recant_fmt::format_str;

#[test]
fn canonical_round_trip() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst fn point(x:u32,y:u32)->Point{let base=Point{x,y};let mut p=Point{x:9,..base};p.x*=6;p.x/=3;p.x%=7;p.x&=15;p.x|=8;p.x<<=2;p.x>>=1;p.x rotl=5;p.x rotr=5;Point{y,..p}}\nconst P=point(1,2)\nfn main(){}\n";
    let formatted = format_str(source).unwrap();
    for text in [
        "Point { x, y }",
        "Point { x: 9, ..base }",
        "Point { y, ..p }",
    ] {
        assert!(formatted.contains(text), "{text}\n{formatted}");
    }
    for (op, value) in [
        ("*=", 6),
        ("/=", 3),
        ("%=", 7),
        ("&=", 15),
        ("|=", 8),
        ("<<=", 2),
        (">>=", 1),
        ("rotl=", 5),
        ("rotr=", 5),
    ] {
        assert!(
            formatted.contains(&format!("p.x {op} {value}")),
            "{formatted}"
        );
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
