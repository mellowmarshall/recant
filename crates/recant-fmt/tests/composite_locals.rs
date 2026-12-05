#![doc = "Initialized composite local source contracts."]
use recant_fmt::format_str;

#[test]
fn composite_locals_canonical_and_idempotent() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nout:u32\nfn main(){with{let p:Point=Point{y:2,x:1};let t:(u32,u64)=(p.x,3);let a:[u32;2]=[t.0;2]}do{out+=a[0]};local p:Point=Point{x:1,y:2}{p.x+=1}delocal p=Point{x:2,y:2}}\n";
    let formatted = format_str(source).unwrap();
    assert!(formatted.contains("Point { y: 2, x: 1 }"), "{formatted}");
    assert!(
        formatted.contains("delocal p = Point { x: 2, y: 2 }"),
        "{formatted}"
    );
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
