#![doc = "Constant enum values, payload matching, and enum impl const fn formatting."]
use recant_fmt::format_str;

fn round_trip(source: &str) -> String {
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted, "{formatted}");
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
    formatted
}

#[test]
fn showcase_is_canonical() {
    let source = include_str!("../../../spec/lang/ed2027/const_fn_enums.rc");
    assert_eq!(round_trip(source), source);
}

#[test]
fn compact_source_gets_canonical_layout() {
    let source = "edition \"2027\"\nenum Option{None,Some(u32)}\nenum Op{Nop,Add{a:u32,b:u32},Both(u32,u32)}\nconst X:Option=Option::Some( 42 )\nconst OP:Op=Op::Add{a:3,b:4}\nconst N:u32=Op::add(1,2).run()+Option::some(5).unwrap_or(0)\nconst assert X!=Option::None&&OP==Op::Add{a:3,b:4}\nx:u32\nimpl Option{const fn some(v:u32)->Self{Self::Some(v)}const fn unwrap_or(self,d:u32)->u32{match self{Self::Some(v)=>v,Self::None=>d}}}\nimpl Op{const fn add(a:u32,b:u32)->Self{Self::Add{a,b}}const fn run(self)->u32{match self{Self::Nop=>{return 0},Self::Add{a,..}=>{return a},Self::Both(a,_)=>{return a}}}}\nfn main(){local o:Option=Option::Some(1){x+=N}delocal o=Option::Some(1)}\n";
    let formatted = round_trip(source);
    for text in [
        "const X: Option = Option::Some(42)",
        "const OP: Op = Op::Add { a: 3, b: 4 }",
        "Op::add(1, 2).run() + Option::some(5).unwrap_or(0)",
        "const assert X != Option::None && OP == Op::Add { a: 3, b: 4 }",
        "    Self::Add { a, b }",
        "      Self::Some(v) => v,",
        "      Self::Add { a, .. } => {",
        "      Self::Both(a, _) => {",
        "  local o: Option = Option::Some(1) {",
        "  } delocal o = Option::Some(1)",
    ] {
        assert!(formatted.contains(text), "{text}\n{formatted}");
    }
}
