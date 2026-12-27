use crate::check_gate::proved;
use crate::support::{Temp, recant, recant_tools};
use recant_cli::exit::Exit;
use recant_smt::solver;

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

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant check --prove on narrow contract terms, live"]
fn narrow_contract_terms_prove_what_the_body_runs() {
    let tools = solver::tools_dir();
    let held = Temp::with("narrow-requires-prove.rc", REQUIRES);
    proved(&tools, held.path().to_str().expect("path"), &["g"]);
    let broken = Temp::with("narrow-ensures-prove.rc", ENSURES);
    let path = broken.path().to_str().expect("path");
    let r = recant_tools(&["check", path, "--prove", "--json"], &tools);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.out
            .contains("{\"procedure\":\"g\",\"outcome\":\"refuted\",\"detail\":\"counterexample: "),
        "{}",
        r.out
    );
}
