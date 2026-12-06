#![doc = "Const function destructuring source checks."]
use recant_fmt::format_str;

#[test]
fn patterns_format_and_round_trip() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst fn f(p:Point)->u32{let _=p;let(a,mut b):(u32,u32)=(1,2);let Point{x,y:mut py,..}=p;let(_,Point{x:n,..})=(0,p);b+=1;py+=1;a+b+x+py+n}\nconst RESULT=f(Point{x:3,y:4})\nfn main(){}\n";
    let formatted = format_str(source).unwrap();
    for expected in [
        "let _ = p",
        "let (a, mut b): (u32, u32) = (1, 2)",
        "let Point { x, y: mut py, .. } = p",
        "let (_, Point { x: n, .. }) = (0, p)",
    ] {
        assert!(formatted.contains(expected), "{expected}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
