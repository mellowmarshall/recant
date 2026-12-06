#![doc = "Strided range formatting."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn strided_loops_formatting() {
    for modifiers in [".step_by(3)", ".step_by(3).rev()", ".rev().step_by(3)"] {
        let source = format!(
            "edition \"2027\"\nconst fn f()->u32{{let mut a:u32=0;for i in (0..11){modifiers}{{a+=i}};a}}\nconst T:[u32;4]=[i for i in (0..11){modifiers}]\nx:u32\nfn main(){{for i in (0..11){modifiers}{{x+=i}}}}"
        );
        let formatted = format_str(&source).unwrap();
        assert_eq!(format_str(&formatted).unwrap(), formatted);
        assert!(
            formatted.contains(&format!("(0..11){modifiers}")),
            "{formatted}"
        );
        assert_eq!(
            parse_checked(&source).unwrap().unspanned(),
            parse_checked(&formatted).unwrap().unspanned()
        );
    }
}
