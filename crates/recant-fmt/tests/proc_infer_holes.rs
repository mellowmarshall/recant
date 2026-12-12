#![doc = "Formatting and AST round-trip checks for procedure call const hole inference."]

use recant_fmt::format_str;
use recant_syntax::parse_checked;

#[test]
fn proc_call_holes_format_idempotently_and_preserve_ast() {
    let source = concat!(
        "edition \"2027\"\n",
        "a: [[i32; 3]; 2]\n",
        "b: [[i32; 4]; 3]\n",
        "out: [[i32; 4]; 2]\n",
        "bins: [u32; 8]\n",
        "fn mul<const R: u32, const K: u32, const C: u32>(x: &[[i32; K]; R], y: &[[i32; C]; K], z: &mut [[i32; C]; R]) {\n",
        "  for r in 0..R { for c in 0..C { for k in 0..K { z[r][c] += x[r][k] * y[k][c] } } }\n",
        "}\n",
        "fn mix<const N: u32, const Q: u32, const ROOT: u32>(arr: &mut [u32; N]) {\n",
        "  arr[0] ^= Q ^ ROOT\n",
        "}\n",
        "fn main() {\n",
        "  cant mul :: < _ , 3 , _ >( &a , &b , &mut out )\n",
        "  recant mul :: < 2 , _ , 4 >( &a , &b , &mut out )\n",
        "  cant mix :: < _ , 3329 , 749 >( &mut bins )\n",
        "  recant mix :: < _ , 3329 , 749 >( &mut bins )\n",
        "}\n",
    );
    let formatted = format_str(source).unwrap();
    assert!(
        formatted.contains("cant mul::<_, 3, _>(&a, &b, &mut out)"),
        "{formatted}"
    );
    assert!(
        formatted.contains("recant mul::<2, _, 4>(&a, &b, &mut out)"),
        "{formatted}"
    );
    assert!(
        formatted.contains("cant mix::<_, 3329, 749>(&mut bins)"),
        "{formatted}"
    );
    assert!(
        formatted.contains("recant mix::<_, 3329, 749>(&mut bins)"),
        "{formatted}"
    );
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(source).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}
