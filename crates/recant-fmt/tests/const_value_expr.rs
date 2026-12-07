#![doc = "Compile-time value expression source and tool tests."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn branch_values_format_and_round_trip() {
    for source in [
        "edition \"2027\"\nconst X:u32=if true{let n=1;n}else if false{2}else{3}\nconst A:[u32;2]=[if i==0{i}else{0} for i in 0..2]\nconst fn f(c:bool)->u32{let n=match c{true=>{let x=2;x},false=>3};return 1+if c{n}else{0}}\nfn main(){}",
        include_str!("../../../spec/lang/ed2027/const_value_expr_showcase.rc"),
    ] {
        let formatted = format_str(source).unwrap();
        assert_eq!(format_str(&formatted).unwrap(), formatted);
        assert_eq!(
            parse_checked(source).unwrap().unspanned(),
            parse_checked(&formatted).unwrap().unspanned()
        );
        assert!(formatted.contains("if "), "{formatted}");
        assert!(formatted.contains(" => "), "{formatted}");
        assert!(formatted.contains("else {\n"), "{formatted}");
    }
}
