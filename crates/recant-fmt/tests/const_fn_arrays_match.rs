#![doc = "Array function and match formatting through parsed source."]
use recant_fmt::format_str;

#[test]
fn array_signatures_indexing_and_match_roundtrip() {
    let source = "edition \"2027\"\nconst fn f(a:[u32;2])->[u32;2]{let mut b=a;b[0]+=1;match b[1]{0=>{b[1]=2},_=>{b[1]^=3}};b}\nx:u32\nfn main(){x+=f([1,2])[0]}\n";
    let formatted = format_str(source).unwrap();
    for text in [
        "f(a: [u32; 2]) -> [u32; 2]",
        "b[0] += 1",
        "b[1] = 2",
        "f([1, 2])[0]",
        "match b[1] {",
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
