#![doc = "Constant record formatting through checked source round trips."]
use recant_fmt::format_str;

#[test]
fn const_records_canonical_and_idempotent() {
    let source = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst P:Point=Point{x:1,y:2}\nconst T:(u32,u32)=(1,2)\nconst A:[Point;4]=[Point{x:i,y:i+1} for i in 0..4]\nx:u32\nfn main(){x+=A[2].y+T.0}\n";
    let formatted = format_str(source).unwrap();
    assert!(formatted.contains("Point { x: 1, y: 2 }"), "{formatted}");
    assert!(formatted.contains("(1, 2)"), "{formatted}");
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
