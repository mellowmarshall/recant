//! The `lift-trips` certificate (#440, #447, #452, `recant_smt::lift_trips`):
//! with Z3, every pass count the lifter states for an in-place loop of the
//! kernels crate and the suite (the lifted programs of energy.lock)
//! proves, one certificate per loop. A loop that a real run passes at its
//! count has a near miss: the count one too small is refuted, and the
//! counterexample's inputs, run on the lifted program on the R-MIR
//! interpreter, pass the loop exactly its count. `ops_loops`' remainder
//! counts prove again with its `llvm.assume` calls taken out, so the
//! proof rests on the path facts that the lifter reads, not on LLVM's
//! assumption that the bound is not 0. The count is proved on
//! the kernels crate's `chacha20::rounds`, and `lift-sim` certifies the
//! arrays fixture's (`arrays.rs`, with its data memory): the test checks
//! that the two IR bodies are the same function.

#[path = "../../../recant-lift/tests/support/passes.rs"]
mod passes;

use crate::support::{arrays_ir, demangled, ir, suite};
use recant_lift::Lifted;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::lift_trips::{near_miss, prove, stated};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::model::Val;

/// Every lifted function of the kernels crate and the suite whose lifter
/// states a pass count: its path, its reading and its lift.
fn counted() -> Vec<(String, Func, Lifted)> {
    let mut out = Vec::new();
    for text in [ir::ir(), suite::ir()] {
        for sym in llvm_ir::defines(text) {
            let Ok(l) = recant_lift::lift(text, &sym) else {
                continue;
            };
            if stated(&l).is_empty() {
                continue;
            }
            let f = llvm_ir::read(text, &sym).expect("read");
            out.push((demangled(&sym), f, l));
        }
    }
    out
}

/// The parameters and the body of the function with Rust path `path` in
/// `text`: its `define` line from its symbol's `(` to `) unnamed_addr`,
/// and every line after it to its `}`. The symbol, the attribute group and
/// the `!guid` are left out: they name the crate, not the code.
fn body<'a>(text: &'a str, path: &str) -> (&'a str, Vec<&'a str>) {
    let sym = llvm_ir::defines(text)
        .into_iter()
        .find(|s| demangled(s) == path)
        .unwrap_or_else(|| panic!("{path} is defined"));
    let at = format!("@{sym}(");
    let mut lines = text
        .lines()
        .skip_while(|l| !(l.starts_with("define") && l.contains(&at)));
    let head = lines.next().expect("the define line");
    let params = &head[head.find(&at).expect("the symbol") + at.len()..];
    let params = &params[..params.find(") unnamed_addr").expect("the parameters' end")];
    let rest = lines.take_while(|l| *l != "}").collect();
    (params, rest)
}

/// The kernels crate's `chacha20::rounds` (whose count the certificate
/// proves) is the arrays fixture's (which `lift-sim` certifies, in
/// `arrays.rs`): the same parameters and the same body, line for line.
fn same_rounds() {
    let k = body(ir::ir(), "kernels::chacha20::rounds");
    let a = body(arrays_ir(), "arrays::chacha20::rounds");
    assert!(k.1.len() > 100, "the body: {} lines", k.1.len());
    assert_eq!(k, a, "the two fixtures' rounds");
}

/// The loops a real run passes at their stated count, by function: the
/// near miss of each is refuted. `ops_loops`' remainder loops are one
/// LLVM block each, which the lifter emits in two arms: the near miss is
/// of the block, and its run enters one copy. `gcd`'s copies of `bb11` after the third
/// are not: a run reaches `bb11~k` with 2^31 (32 passes) only for `k <= 2`
/// (from `k = 1`, `v` is a difference of two odd words shifted right at
/// least once, so it is below 2^31, and `u`, the lesser word of the last
/// pair, is too). Their count 32 is sound, not tight: a tighter one needs
/// a fact over two copies' words, which the relation does not carry. (Z3
/// leaves `bb11~3` at 31, every earlier loop exact, unknown at the
/// attempt limit, so no test claims it.)
const TIGHT: [(&str, &[&str]); 3] = [
    ("kernels::ops_loops", &["bb6.epil", "bb14.epil"]),
    ("kernels::chacha20::rounds", &["bb5"]),
    (
        "suite::arith::gcd",
        &["bb6", "bb8", "bb11~0", "bb11~1", "bb11~2"],
    ),
];

/// `ops_loops` read from its IR with no `llvm.assume` call (the
/// remainder preheaders assume `%xtraiter58 != 0` and `%xtraiter != 0`).
fn ops_loops_without_assume() -> Func {
    let sym = llvm_ir::defines(ir::ir())
        .into_iter()
        .find(|s| demangled(s) == "kernels::ops_loops")
        .expect("ops_loops is defined");
    let text: String = ir::ir()
        .lines()
        .filter(|l| !l.trim_start().starts_with("tail call void @llvm.assume("))
        .flat_map(|l| [l, "\n"])
        .collect();
    let calls = |t: &str| {
        let (_, lines) = body(t, "kernels::ops_loops");
        lines.iter().filter(|l| l.contains("@llvm.assume(")).count()
    };
    assert_eq!((calls(ir::ir()), calls(&text)), (2, 0), "the assumes");
    llvm_ir::read(&text, &sym).expect("read")
}

/// The near miss `c` with its input `k` below `limit` (a premise before
/// each check): its counterexample is a real input still, with a short
/// run. `ops_loops`' main loops run `n >> 3` passes, and from `n` near
/// 2^32 that is 2^29 passes on the R-MIR interpreter, too long for a test.
fn below(mut c: Certificate, k: usize, limit: u32) -> Certificate {
    let x = &c.inputs[k];
    let bound = format!("(assert (bvult {x} (_ bv{limit} 32)))\n(check-sat)");
    c.query = c.query.replace("(check-sat)", &bound);
    c
}

/// With Z3: each stated count proves (unsat at its rlimit), and
/// `ops_loops`' with no `llvm.assume` too. For each loop of [`TIGHT`],
/// the count one less is refuted, and the counterexample's inputs pass
/// the loop exactly its count on the lifted program (the passes of every
/// copy of its block: a run enters one).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_stated_count_proves_and_each_near_miss_is_a_real_run() {
    same_rounds();
    let z3 = crate::support::z3();
    let all = counted();
    let names: Vec<&str> = all.iter().map(|(n, ..)| n.as_str()).collect();
    let want: Vec<&str> = TIGHT.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, want, "the counted functions");
    for ((name, f, l), (_, tight)) in all.iter().zip(TIGHT) {
        let counts = stated(l);
        for k in 0..counts.len() {
            let (v, exact) = prove(&z3, f, l, &counts, k, name).expect("ran");
            let form = if exact {
                "earlier loops exact"
            } else {
                "summaries"
            };
            eprintln!(
                "{name} {:?}: {:?} ({form}), rlimit {}",
                counts[k], v.outcome, v.rlimit
            );
            assert_eq!(v.outcome, Outcome::Proved, "{name} {:?}", counts[k]);
            if name == "kernels::ops_loops" {
                let g = ops_loops_without_assume();
                let (v, _) = prove(&z3, &g, l, &counts, k, name).expect("ran");
                eprintln!("{name} {:?} with no assume: rlimit {}", counts[k], v.rlimit);
                assert_eq!(v.outcome, Outcome::Proved, "{:?}, no assume", counts[k]);
            }
        }
        for block in tight {
            let k = counts.iter().position(|(b, _)| b == block).expect("stated");
            let mut c = near_miss(f, l, &counts, k, name).expect("built");
            if name == "kernels::ops_loops" {
                c = below(c, 2, 1 << 10);
            }
            let v = cert::prove(&z3, &c).expect("ran");
            eprintln!("{name} {block} one less: rlimit {}", v.rlimit);
            let Outcome::Refuted(model) = &v.outcome else {
                panic!("{name} {block}: {:?}", v.outcome);
            };
            // the inputs, in parameter order (the summaries' come after)
            let args: Vec<u32> = model[..f.params.len()]
                .iter()
                .map(|(_, x)| match x {
                    Val::Bv(w) => u32::try_from(*w).expect("a word"),
                    Val::Bool(_) => panic!("a word"),
                })
                .collect();
            let ran = passes::passes(l, &args).expect("the run ends");
            let at: u64 = ran.iter().filter(|(b, _)| b == block).map(|(_, n)| n).sum();
            eprintln!("{name} {block}: {args:x?} passes it {at}");
            assert_eq!(at, counts[k].1 as u64, "{name} {block} on {args:x?}");
        }
    }
}
