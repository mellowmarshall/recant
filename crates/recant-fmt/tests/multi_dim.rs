#![doc = "Nested array formatting through the formatter API."]
#[test]
fn multi_dim_canonical_and_idempotent() {
    let source = "edition \"2027\"\nconst M:[[u32;2];2]=[[1,2];2]\nmat:[[u32;2];2]\nfn main(){mat[0][1]+=M[1][0]}\n";
    let once = recant_fmt::format_str(source).unwrap();
    assert_eq!(recant_fmt::format_str(&once).unwrap(), once);
    assert!(
        once.contains("const M: [[u32; 2]; 2] = [[1, 2]; 2]"),
        "{once}"
    );
    assert!(once.contains("mat[0][1] += M[1][0]"), "{once}");
}
