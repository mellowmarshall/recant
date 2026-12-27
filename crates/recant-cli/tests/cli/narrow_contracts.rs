use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const ENSURES: &str = "edition \"2027\"
ga: u8
gb: u8
gq: u8
fn g(a: &u8, b: &u8, q: &mut u8)
  requires a <= 255 && b <= 255 && q == 0
  ensures q == 0 && (a + b) >= a
{
  q ^= 0
}
fn main() {
  cant g(&ga, &gb, &mut gq)
  assert (ga + gb) >= ga
}
// run: { ga = 250, gb = 10 } -> stop SAssert
// run: { ga = 3, gb = 4 } -> { ga = 3, gb = 4 }
";

const REQUIRES: &str = "edition \"2027\"
ga: u8
gb: u8
gq: u8
fn g(a: &u8, b: &u8, q: &mut u8)
  requires (a + b) > 3
{
  assert (a + b) > 3
  q ^= 1
}
fn main() {
  cant g(&ga, &gb, &mut gq)
}
// run: { ga = 128, gb = 128 } -> stop SAssert
// run: { ga = 3, gb = 4 } -> { ga = 3, gb = 4, gq = 1 }
";

#[test]
fn narrow_contract_terms_wrap_as_the_body_does_on_every_engine() {
    for (name, src) in [("ensures", ENSURES), ("requires", REQUIRES)] {
        let file = Temp::with(&format!("narrow-{name}.rc"), src);
        let path = file.path().to_str().expect("path");
        for engine in ["both", "native"] {
            let r = recant(&["test", path, "--engine", engine]);
            assert_eq!(r.code, Exit::Ok, "{name} {engine}: {r:?}");
            assert!(r.out.contains("2/2 vectors"), "{name} {engine}: {r:?}");
        }
    }
    let file = Temp::with("narrow-ensures-fuzz.rc", ENSURES);
    let r = recant(&["fuzz", file.path().to_str().expect("path")]);
    assert!(r.out.starts_with("FAIL "), "{r:?}");
}
