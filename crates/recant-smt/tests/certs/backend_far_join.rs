//! A join's assertion at its own come-from when its label is far (#375
//! review): in the far forms the condition's instruction is the near pair
//! (`P_hL` the `CBNZ` of a far conditional entry, `P_nL` the `BNZ` of a far
//! conditional jump), and `P_tL` and `P_sL` are the far `CBRA` and `BRA`
//! (`recant_backend::far`). `if a == 0 then b += 1 else c += 1 (34,000
//! times) fi b == 1` makes label 3 (the out-of-line `else` arm, #692) a far
//! entry; with its arms swapped, label 1 is a far jump. Each proves the whole-run `backend` of words
//! alone, and, compiled with `msize` 1 (so its certificates model memory
//! and flags), the whole-run `backend` forward and backward: the stop at
//! the join is a `TCome` at the near pair, and its state is compared
//! there.

use crate::backend_memory_near::outcome;
use crate::backend_memory_sim_near::parsed;
use recant_backend::{compile, compile_mem};
use recant_mir::wf;
use recant_smt::backend_cert::{backend, backend_backward};
use recant_smt::cert::Outcome;
use std::time::Instant;

/// The program with `then` and `else` as its arms.
pub fn program(then: &str, other: &str) -> String {
    format!("a b c\nprocedure main\n  if a == 0 then\n    {then}\n  else\n    {other}\n  fi b == 1")
}

/// Each program proves its whole-run certificates; `label` is the near
/// pair's asm label that its far form must have.
fn proves(src: &str, label: &str, name: &str) {
    let m = parsed(src);
    let c = wf::check(&m).expect("checked");
    let t = Instant::now();
    let p = compile(&c).expect("compiles");
    assert!(p.program.labels.contains_key(label), "{name}: no {label}");
    let words = backend(&c, &p, name).expect("built");
    assert_eq!(outcome(&words), Outcome::Proved, "{name}");
    let pm = compile_mem(&c, 1).expect("compiles");
    assert!(pm.program.labels.contains_key(label), "{name}: no {label}");
    for cert in [backend(&c, &pm, name), backend_backward(&c, &pm, name)] {
        let cert = cert.expect("built");
        assert_eq!(outcome(&cert), Outcome::Proved, "{}", cert.name);
    }
    println!(
        "{name}: {} words, three certificates in {:.1} s",
        p.program.machine.prog.len(),
        t.elapsed().as_secs_f64()
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_far_join_s_assertion_stops_at_its_near_pair() {
    let fill = vec!["c += 1"; 34_000].join("; ");
    proves(&program("b += 1", &fill), "main_h3", "far entry");
    proves(&program(&fill, "b += 1"), "main_n1", "far jump");
}
