#![doc = "Constant expression formatter round trips."]
use recant_fmt::format_str;

#[test]
fn const_exprs_format_idempotently() {
    let source = "edition \"2027\"\nconst K=4\na:[u32;K*2]\nfn f<const N:u32>(){for i in 0..N-1{}; for j in 0..(N-1){}}\n#[budget(data<=K*4)]\nfn main(){cant f::<K/2>(); cant f::<(1<<K)>(); recant f::<~0&7>()}\n";
    let formatted = format_str(source).unwrap();
    for expected in [
        "[u32; K * 2]",
        "0..N - 1",
        "0..(N - 1)",
        "f::<K / 2>()",
        "f::<(1 << K)>()",
        "f::<~0 & 7>()",
        "data <= K * 4",
    ] {
        assert!(formatted.contains(expected), "{expected}: {formatted}");
    }
    assert_eq!(formatted, format_str(&formatted).unwrap());
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}

#[test]
fn const_exprs_budget_unary_and_byte_length_format() {
    let source = concat!(
        "edition \"2027\"\n",
        "const N = 8\n",
        "#[budget(data <= ~0 & 7)]\n",
        "fn f1() {}\n",
        "#[budget(data <= -1 & 7)]\n",
        "fn f2() {}\n",
        "#[budget(data <= -(N - 4))]\n",
        "fn f3() {}\n",
        "#[budget(data <= (len(b\"abc\") + 1))]\n",
        "fn main() {}\n",
    );
    let formatted = format_str(source).unwrap();
    for expected in [
        "#[budget(data <= ~0 & 7)]",
        "#[budget(data <= -1 & 7)]",
        "#[budget(data <= -(N - 4))]",
        "#[budget(data <= (len(b\"abc\") + 1))]",
    ] {
        assert!(formatted.contains(expected), "{expected}: {formatted}");
    }
    assert_eq!(formatted, format_str(&formatted).unwrap());
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
