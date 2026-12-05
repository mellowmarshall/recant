#![doc = "Tuple formatting through the formatter API."]

#[test]
fn tuples_format_canonically_and_idempotently() {
    let source = "edition \"2027\"\np:((u32,u32),u64)\nfn main(){p . 0 . 1+=2}\n";
    let formatted = recant_fmt::format_str(source).unwrap();
    assert!(formatted.contains("p: ((u32, u32), u64)"), "{formatted}");
    assert!(formatted.contains("p.0.1 += 2"), "{formatted}");
    assert_eq!(recant_fmt::format_str(&formatted).unwrap(), formatted);
    let showcase = include_str!("../../../spec/lang/ed2027/tuples.rc");
    assert_eq!(recant_fmt::format_str(showcase).unwrap(), showcase);
}
