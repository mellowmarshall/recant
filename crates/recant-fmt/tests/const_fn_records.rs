#![doc = "Composite const function formatting and checked round trips."]
use recant_fmt::format_str;

#[test]
fn composite_signatures_literals_mutation_and_projection() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst fn point(x:u32,y:u32)->Point{let mut p=Point{y:y,x:x,};p.x+=1;p.y^=2;p}\nconst fn pair(p:Point)->(u32,u32){let mut t:(u32,u32)=(p.x,p.y,);t.0=9;t.1-=1;t}\nconst P:Point=point(1,2)\nx:u32\nfn main(){x^=pair(P).1+point(2,3).x}\n";
    let formatted = format_str(source).unwrap();
    for text in [
        "point(x: u32, y: u32) -> Point",
        "pair(p: Point) -> (u32, u32)",
        "p.x += 1",
        "t.0 = 9",
        "pair(P).1",
        "point(2, 3).x",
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
