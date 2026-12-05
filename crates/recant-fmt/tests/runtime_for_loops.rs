#![doc = "Runtime and reversed range loops."]
use recant_fmt::format_str;

#[test]
fn runtime_for_round_trip() {
    for range in [
        "lo..hi",
        "lo..=hi",
        "(lo..hi).rev()",
        "(lo..=hi).rev()",
        "(lo + 1)..(hi - 1)",
    ] {
        let src = format!(
            "edition \"2027\"\nlo: u32\nhi: u32\nx: u32\nfn main(){{for i in {range}{{x+=i}}}}"
        );
        let out = format_str(&src).unwrap();
        assert!(out.contains(&format!("for i in {range} {{")), "{out}");
        assert_eq!(format_str(&out).unwrap(), out);
        assert_eq!(
            recant_syntax::parse_checked(&src).unwrap().unspanned(),
            recant_syntax::parse_checked(&out).unwrap().unspanned()
        );
    }
}
