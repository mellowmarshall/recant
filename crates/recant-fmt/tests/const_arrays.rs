#![doc = "Typed constant table formatting."]

#[test]
fn const_arrays_canonical_and_idempotent() {
    let source =
        "edition \"2027\"\nconst K:[u32;4]=[1,2,3,4]\nconst PAD:[u8;8]=[0;8]\nfn main(){}\n";
    let once = recant_fmt::format_str(source).unwrap();
    assert_eq!(recant_fmt::format_str(&once).unwrap(), once);
    assert!(once.contains("const K: [u32; 4] = [1, 2, 3, 4]"), "{once}");
    assert!(once.contains("const PAD: [u8; 8] = [0; 8]"), "{once}");
}
