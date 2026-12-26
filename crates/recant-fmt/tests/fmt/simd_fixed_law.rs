#![doc = "Canonical formatting and idempotent round-trip tests for Edition 2027 SIMD, fixed-point, and law/proof forms."]

use crate::cli_fixture::{comments, has, spellings};
use recant_fmt::format_str;

fn round_trip(source: &str) -> String {
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted, "idempotence");
    assert_eq!(spellings(source), spellings(&formatted), "{formatted}");
    assert_eq!(comments(source), comments(&formatted), "{formatted}");
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned(),
        "{formatted}"
    );
    formatted
}

#[test]
fn simd_fixed_and_law_proof_format_cleanly_and_idempotently() {
    let messy = r#"edition "2027"
const HALF:q16=q16::from_raw(32768)
const HALF32:q32=q32::from_raw(2147483648)
v:simd<u32,4>
w:simd<u32,4>
s:secret simd<u16,4>
a:q16
b:q16
x:q32
y:q32
fn lift(l:&mut q16,r:&q16){l+=qmul(r,HALF)}
law rot_id(vec:&mut simd<u32,4>){
  rotl_lanes(vec,1)
  swap_lanes(vec,0,2)
  swap(vec[0],vec[2])
  rotr_lanes(vec,1)
}
pub proof lift_ok for lift(l:&mut q16,r:&q16)needs[]fails[Assert]{
  local snap:i32=q16::to_raw(l){
    cant lift(l,r)
    recant lift(l,r)
    assert q16::to_raw(l)==snap
  }delocal snap=q16::to_raw(l)
}
fn main(){
  v+=splat(3)
  v+=w
  s^=splat(1)
  x+=qmul(y,HALF32)
  cant rot_id(&mut v)
  cant lift_ok(&mut a,&b)
}
"#;
    let formatted = round_trip(messy);
    has(
        &formatted,
        &[
            "const HALF: q16 = q16::from_raw(32768)\n",
            "v: simd<u32, 4>\n",
            "s: secret simd<u16, 4>\n",
            "  l += qmul(r, HALF)\n",
            "law rot_id(vec: &mut simd<u32, 4>) {\n",
            "  rotl_lanes(vec, 1)\n",
            "  swap_lanes(vec, 0, 2)\n",
            "  swap(vec[0], vec[2])\n",
            "  rotr_lanes(vec, 1)\n",
            "pub proof lift_ok for lift(l: &mut q16, r: &q16) needs [] fails [Assert] {\n",
            "  v += splat(3)\n",
            "  x += qmul(y, HALF32)\n",
        ],
    );
}
