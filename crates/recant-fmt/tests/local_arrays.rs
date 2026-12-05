#![doc = "Scoped array formatting."]

#[test]
fn local_arrays_are_canonical_and_idempotent() {
    let source = "edition \"2027\"\nfn main(){local secret buf:[u32;4]{buf[0]^=1;buf[0]^=1}delocal buf;with{let scratch:secret [u64;2];scratch[0]^=1}do{x^=len(scratch)}}\n";
    let once = recant_fmt::format_str(source).unwrap();
    assert_eq!(recant_fmt::format_str(&once).unwrap(), once);
    for text in [
        "local secret buf: [u32; 4] {",
        "let scratch: secret [u64; 2]",
        "} delocal buf",
    ] {
        assert!(once.contains(text), "{once}");
    }
}
