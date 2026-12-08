#![doc = "Postfix suffixes on literal and parenthesized constant receivers: canonical layout."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

const MESSY: &str = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nconst A:u32=5\nconst B:u32=3\nconst C0 = ( A+B ) . count_ones ( )\nconst C1 = [ 1,2,3 ] . reverse ( ) . first ( )\nconst C2 = b\"abc\" . starts_with ( b\"a\" )\nconst C3 = 16 . ilog2 ( )\nconst C4 = Point{x:1,y:2} . norm ( )\nconst C5 = ( 1,2 ) . 0\nconst C6 = [1,2,3] [ 1 ]\nconst C7 = [[1,2],[3,4]] [1] . sum ( )\nconst C8 = (A+B).abs_diff ( B ).count_ones()   as  u8\nconst C9 = Point{x:1,y:2}.x+( 10,20 ).1\nconst C10: [u32; 2 . pow ( 2 )] = [ 9;4 ]\nconst C11 = b\"abc\" . reverse ( ) [ 0 ]\nconst C12 = -  3 . max ( 2 )\nconst fn tail(a:u32)->[u32;1]{let pair=[a,6]\n[pair[1]]}\nout:u32\nimpl Point{const fn norm(self)->u32{self.x*self.x+self.y*self.y}}\nfn main(){out+=[ 1,2,3 ] . sum ( )+16 . ilog2 ( )+( 10+6 ) . ilog2 ( )+( 1,2 ) . 1}\n";

#[test]
fn postfix_receivers_format_tightly_and_idempotently() {
    let formatted = format_str(MESSY).unwrap();
    for line in [
        "const C0 = (A + B).count_ones()",
        "const C1 = [1, 2, 3].reverse().first()",
        "const C2 = b\"abc\".starts_with(b\"a\")",
        "const C3 = 16.ilog2()",
        "const C4 = Point { x: 1, y: 2 }.norm()",
        "const C5 = (1, 2).0",
        "const C6 = [1, 2, 3][1]",
        "const C7 = [[1, 2], [3, 4]][1].sum()",
        "const C8 = (A + B).abs_diff(B).count_ones() as u8",
        "const C9 = Point { x: 1, y: 2 }.x + (10, 20).1",
        "const C10: [u32; 2.pow(2)] = [9; 4]",
        "const C11 = b\"abc\".reverse()[0]",
        "const C12 = -3.max(2)",
        "  let pair = [a, 6]\n  [pair[1]]\n",
        "  out += [1, 2, 3].sum() + 16.ilog2() + (10 + 6).ilog2() + (1, 2).1",
    ] {
        assert!(formatted.contains(line), "{line}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(MESSY).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}

#[test]
fn ranges_and_range_modifiers_keep_their_layout() {
    let source = "edition \"2027\"\n\nconst fn f() -> u32 {\n  let mut t = 0\n  for i in 0..10 {\n    t += i\n  }\n  for i in 0..=10 {\n    t += i\n  }\n  for v in [1, 2].rev() {\n    t += v\n  }\n  for v in [1, 2, 3, 4].step_by(2) {\n    t += v\n  }\n  t\n}\nfn main() {}\n";
    assert_eq!(format_str(source).unwrap(), source);
}
