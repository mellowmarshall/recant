#![doc = "Const generic compile-time function integration."]
use recant_fmt::format_str;

#[test]
fn const_fn_generics_format_and_roundtrip() {
    let source = "edition \"2027\"\nconst fn iota<const N:u32>()->[u32;N]{[i for i in 0..N]}\nconst fn f<const N:u32>(a:[u32;N])->u32{a[0]}\nconst A:[u32;4]=iota::<4>()\nout:u32\nfn main(){out+=f::<4>(A)}";
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert!(
        formatted.contains("const fn f<const N: u32>(a: [u32; N]) -> u32"),
        "{formatted}"
    );
    assert!(formatted.contains("iota::<4>()"), "{formatted}");
    assert!(formatted.contains("f::<4>(A)"), "{formatted}");
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}

#[test]
fn qualified_const_fn_turbofish() {
    let source = "edition \"2027\"\nimport \"lib.rc\" as lib\nconst fn f<const N:u32>()->[u32;N]{lib::iota::<N>()}\nout:u32\nfn main(){out+=lib::sum::<2>([1,2])}";
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert!(formatted.contains("lib::iota::<N>()"), "{formatted}");
    assert!(formatted.contains("lib::sum::<2>([1, 2])"), "{formatted}");
}
