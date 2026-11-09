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
//!
//! A block that the lifter emits in two arms has a copy in each, and each
//! copy states its own count; the block's one certificate claims every
//! entry, so it proves each copy's count only when the copies state one
//! count (`stated` refuses the block otherwise, #455). A Tier 1 test
//! checks that on the real copies.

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
            let counts = stated(&l).unwrap_or_else(|e| panic!("{sym}: {e}"));
            if counts.is_empty() {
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
/// of the block, and its run enters one copy. `gcd`'s copies of `bb11`
/// from the fourth have counts from their start's bit length (#455,
/// `recant_lift`'s `trips/bits.rs`): `32 - (k - 1) / 2` for `bb11~k`,
/// `k >= 3`. `bb11~3`'s 31 is tight, a run passes it 31 times
/// (crates/recant-lift/tests/trips_odd.rs), but its near miss (30, every
/// earlier loop exact) is unknown at the attempt limit, so the run is its
/// refutation and it is not here. From `bb11~4` on the counts are sound,
/// not tight (the most found on runs: 30, 29 and 28 for `bb11~4` to
/// `bb11~6`).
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
        let counts = stated(l).expect("one count per block");
        each_copy_has_its_blocks_count(l, &counts);
        for k in 0..counts.len() {
            let (v, exact) = prove(&z3, f, l, &counts, k, name).expect("ran");
            let form = if exact {
                "earlier loops exact"
            } else {
                "summaries"
            };
            let at = copies(l, &counts[k].0);
            eprintln!(
                "{name} {:?} (loops {at:?}): {:?} ({form}), rlimit {}",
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

/// The lifter's index of each copy of loop block `block` of `l` (the
/// trips in its order) that states a count.
fn copies(l: &Lifted, block: &str) -> Vec<usize> {
    (l.trips.iter().enumerate())
        .filter(|(_, t)| t.block == block && t.passes.is_ok())
        .map(|(k, _)| k)
        .collect()
}

/// Each copy's count is the count `counts` ([`stated`]) gives its block,
/// so the block's certificate proves it.
fn each_copy_has_its_blocks_count(l: &Lifted, counts: &[(String, usize)]) {
    for (k, t) in l.trips.iter().enumerate() {
        if let Ok(c) = &t.passes {
            let n = usize::try_from(c.n).expect("a count");
            assert!(counts.contains(&(t.block.clone(), n)), "loop {k}: {t:?}");
        }
    }
}

/// The blocks of `l` with more than one copy that states a count, each
/// with its copies ([`copies`]).
fn several(l: &Lifted) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for t in &l.trips {
        let at = copies(l, &t.block);
        if at.len() > 1 && !out.iter().any(|(b, _)| *b == t.block) {
            out.push((t.block.clone(), at));
        }
    }
    out
}

/// The copies of a counted block on the real lifted programs (#455):
/// `ops_loops` emits each remainder loop on two arms (loops 0 and 2 are
/// `bb6.epil`, 3 and 5 `bb14.epil`), each copy stating 7. `gcd`'s 33
/// copies of `bb11` come from the lifter's unrolling of the outer loop, so
/// each has its own label `bb11~k` (as in the checker's unrolling,
/// `recant_smt::llvm_unroll::by`) and its own certificate. Each copy's
/// count is its block's in [`stated`]. With loop 2 (the second copy of
/// `bb6.epil`) stating 6, [`stated`] refuses the block by name: one
/// certificate of the block cannot prove 7 for one copy and 6 for the
/// other. Light: no Z3.
#[test]
fn each_copy_of_a_counted_block_states_the_count_its_certificate_proves() {
    let lift = |text: &str, path: &str| {
        let sym = llvm_ir::defines(text)
            .into_iter()
            .find(|s| demangled(s) == path)
            .unwrap_or_else(|| panic!("{path} is defined"));
        recant_lift::lift(text, &sym).expect("lifts")
    };
    let ops = lift(ir::ir(), "kernels::ops_loops");
    let gcd = lift(suite::ir(), "suite::arith::gcd");
    let s = |b: &str, at: &[usize]| (b.to_string(), at.to_vec());
    let two = vec![s("bb6.epil", &[0, 2]), s("bb14.epil", &[3, 5])];
    assert_eq!(several(&ops), two);
    assert_eq!((several(&gcd), gcd.trips.len()), (vec![], 35));
    for l in [&ops, &gcd] {
        let counts = stated(l).expect("one count per block");
        each_copy_has_its_blocks_count(l, &counts);
    }
    let seven = |b: &str| (b.to_string(), 7);
    let want = vec![seven("bb6.epil"), seven("bb14.epil")];
    assert_eq!(stated(&ops), Ok(want));
    let mut six = ops.clone();
    let Ok(c) = &mut six.trips[2].passes else {
        panic!("loop 2 states a count")
    };
    c.n = 6;
    let refused = "the copies of `%bb6.epil` state different counts (loop 0: 7, loop 2: 6), and its certificate claims each entry of the block";
    assert_eq!(stated(&six), Err(refused.to_string()));
}
