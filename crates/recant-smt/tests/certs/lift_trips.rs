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
pub(super) mod passes;

use crate::support::{arrays_ir, demangled, ir, suite};
use crate::target32::target32_ir::{KERNELS32, OTHERS32};
use recant_lift::Lifted;
use recant_lift::trips::Sum;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::lift_trips::{
    certificate, lemma, lemma_func, near_miss, prove, rests, stated, sums,
};
use recant_smt::llvm_ir::{self, Arg, Func, Ins, Kind, Term};
use recant_smt::model::Val;

/// Every lifted function of `texts` whose lifter states a pass count: its
/// path, its reading and its lift.
fn counted_in(texts: &[&str]) -> Vec<(String, Func, Lifted)> {
    let mut out = Vec::new();
    for &text in texts {
        let Ok(lift_gated) = recant_lift::gate(text) else {
            continue;
        };
        let smt_gated = llvm_ir::gate(text).expect("gate");
        for sym in llvm_ir::defines(text) {
            let Ok(l) = recant_lift::lift_gated(&lift_gated, &sym) else {
                continue;
            };
            let counts = stated(&l).unwrap_or_else(|e| panic!("{sym}: {e}"));
            if counts.is_empty() && l.whole.is_none() {
                continue;
            }
            let f = llvm_ir::read_gated(&smt_gated, &sym).expect("read");
            out.push((demangled(&sym), f, l));
        }
    }
    out
}

/// Every lifted function of the host kernels crate and suite whose lifter
/// states a pass count.
fn counted() -> Vec<(String, Func, Lifted)> {
    counted_in(&[ir::ir_host(), suite::ir()])
}

/// The committed RV32IM fixture modules (`kernels`, `suite`, `gaps`, `outputs`).
fn rv32_texts() -> [&'static str; 4] {
    [KERNELS32, OTHERS32[0].1, OTHERS32[1].1, OTHERS32[2].1]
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
    let k = body(ir::ir_host(), "kernels::chacha20::rounds");
    let a = body(arrays_ir(), "arrays::chacha20::rounds");
    assert!(k.1.len() > 100, "the body: {} lines", k.1.len());
    assert_eq!(k, a, "the two fixtures' rounds");
}

/// The loops a real run passes at their stated count, by function: the
/// near miss of each is refuted. `ops_loops`' remainder loops are one
/// LLVM block each, which the lifter emits in two arms: the near miss is
/// of the block, and its run enters one copy. `gcd`'s copies of `bb11`
/// from the fourth have counts from the sum of their two words (#463,
/// `recant_lift`'s `trips/bits.rs`): `34 - k` for `bb11~k`, `k >= 3`.
/// Each of `bb11~3` … `bb11~31` is tight, a run passes it its count
/// (crates/recant-lift/tests/trips_odd.rs), but their near misses (every
/// earlier loop exact) are unknown at the attempt limit, so the runs are
/// their refutations and they are not here. No run enters `bb11~32`.
const TIGHT: [(&str, &[&str]); 3] = [
    ("kernels::ops_loops", &["bb6.epil", "bb14.epil"]),
    ("kernels::chacha20::rounds", &["bb5"]),
    (
        "suite::arith::gcd",
        &["bb6", "bb8", "bb11~0", "bb11~1", "bb11~2"],
    ),
];

/// The five fast non-`gcd` RV32IM functions with stated pass counts
/// (`suite::arith::gcd` is checked in Tier 1; its `Sum` proof shape matches
/// x86-64 `gcd` and takes minutes cold).
const RV32_TIGHT: [(&str, &[&str]); 5] = [
    ("kernels::ops_loops", &["bb22"]),
    ("kernels::chacha20::block_words", &["inl.0.bb5"]),
    ("kernels::chacha20::block", &["inl.1.inl.0.bb5"]),
    ("kernels::chacha20::rounds", &["bb5"]),
    ("suite::checksum::crc32c_word", &["bb5"]),
];

/// With Z3: refute each block in `tight` at one pass below its stated count
/// and confirm the counterexample passes that block exactly its stated count
/// on the lifted program.
fn check_tight(
    z3: &recant_smt::solver::Z3,
    name: &str,
    f: &Func,
    l: &Lifted,
    counts: &[(String, usize)],
    tight: &[&str],
) {
    recant_smt::cert_par::each(tight, |block| {
        let k = counts.iter().position(|(b, _)| b == block).expect("stated");
        let mut c = near_miss(f, l, counts, k, name).expect("built");
        if name.ends_with("kernels::ops_loops") {
            c = below(c, 2, 1 << 10);
        }
        let v = cert::prove(z3, &c).expect("ran");
        eprintln!("{name} {block} one less: rlimit {}", v.rlimit);
        let Outcome::Refuted(model) = &v.outcome else {
            panic!("{name} {block}: {:?}", v.outcome);
        };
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
    });
}

/// `ops_loops` read from its IR with no `llvm.assume` call (the
/// remainder preheaders assume `%xtraiter58 != 0` and `%xtraiter != 0`).
fn ops_loops_without_assume() -> Func {
    let sym = llvm_ir::defines(ir::ir_host())
        .into_iter()
        .find(|s| demangled(s) == "kernels::ops_loops")
        .expect("ops_loops is defined");
    let text: String = ir::ir_host()
        .lines()
        .filter(|l| !l.trim_start().starts_with("tail call void @llvm.assume("))
        .flat_map(|l| [l, "\n"])
        .collect();
    let calls = |t: &str| {
        let (_, lines) = body(t, "kernels::ops_loops");
        lines.iter().filter(|l| l.contains("@llvm.assume(")).count()
    };
    assert_eq!((calls(ir::ir_host()), calls(&text)), (2, 0), "the assumes");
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
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_every_stated_count_proves_and_each_near_miss_is_a_real_run() {
    same_rounds();
    let z3 = crate::support::z3();
    let all = counted();
    let names: Vec<&str> = all.iter().map(|(n, ..)| n.as_str()).collect();
    let want: Vec<&str> = TIGHT.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, want, "the counted functions");
    let items: Vec<_> = all.iter().zip(TIGHT).collect();
    let no_assume = ops_loops_without_assume();
    recant_smt::cert_par::each(&items, |((name, f, l), (_, tight))| {
        let counts = stated(l).expect("one count per block");
        each_copy_has_its_blocks_count(l, &counts);
        facts_prove(&z3, f, l, name);
        super::lift_trips_whole::whole_proves(&z3, f, l, name);
        let ks: Vec<usize> = (0..counts.len()).collect();
        recant_smt::cert_par::each(&ks, |&k| {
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
                let (v, _) = prove(&z3, &no_assume, l, &counts, k, name).expect("ran");
                eprintln!("{name} {:?} with no assume: rlimit {}", counts[k], v.rlimit);
                assert_eq!(v.outcome, Outcome::Proved, "{:?}, no assume", counts[k]);
            }
        });
        check_tight(&z3, name, f, l, &counts, tight);
        if name == "suite::arith::gcd" {
            let zero_k = counts.iter().position(|(b, _)| b == "bb11~32").expect("32");
            assert_eq!(counts[zero_k].1, 0);
            assert!(near_miss(f, l, &counts, zero_k, name).is_err());
            let prev_zero = certificate(f, l, &[], &("bb11~31".into(), 0), name).expect("built");
            let v = cert::prove(&z3, &prev_zero).expect("ran");
            eprintln!("{name} bb11~31 at 0 passes: rlimit {}", v.rlimit);
            assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
        }
    });
    let rv32 = counted_in(&rv32_texts());
    let rv32_items: Vec<_> = RV32_TIGHT
        .iter()
        .map(|(want, tight)| {
            let entry = rv32
                .iter()
                .find(|(n, ..)| n == want)
                .unwrap_or_else(|| panic!("missing rv32im {want}"));
            (entry, *tight)
        })
        .collect();
    recant_smt::cert_par::each(&rv32_items, |((name, f, l), tight)| {
        let counts = stated(l).expect("one count per block");
        each_copy_has_its_blocks_count(l, &counts);
        assert!(several(l).is_empty(), "{name}");
        for k in 0..counts.len() {
            let (v, _) = prove(&z3, f, l, &counts, k, &format!("rv32 {name}")).expect("ran");
            eprintln!(
                "rv32 {name} {:?}: {:?}, rlimit {}",
                counts[k], v.outcome, v.rlimit
            );
            assert_eq!(v.outcome, Outcome::Proved, "rv32 {name} {:?}", counts[k]);
        }
        check_tight(&z3, &format!("rv32 {name}"), f, l, &counts, tight);
    });
}

/// Tier 1 (no Z3): all six RV32IM counted functions from `KERNELS32` and
/// `OTHERS32` state their expected counts, single copies, and `ops_loops`
/// carries no `@llvm.assume` calls on RV32IM.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_rv32im_counted_blocks_state_their_expected_counts() {
    let all = counted_in(&rv32_texts());
    let names: Vec<&str> = all.iter().map(|(n, ..)| n.as_str()).collect();
    let want = [
        "kernels::ops_loops",
        "kernels::chacha20::block_words",
        "kernels::chacha20::block",
        "kernels::chacha20::rounds",
        "suite::arith::gcd",
        "suite::checksum::crc32c_word",
    ];
    assert_eq!(names, want, "rv32im counted functions");
    let assumes = body(KERNELS32, "kernels::ops_loops")
        .1
        .iter()
        .filter(|ln| ln.contains("@llvm.assume("))
        .count();
    assert_eq!(assumes, 0, "rv32im ops_loops assumes");
    for (name, _, l) in &all {
        let counts = stated(l).expect("one count per block");
        each_copy_has_its_blocks_count(l, &counts);
        assert!(several(l).is_empty(), "{name}");
        match name.as_str() {
            "kernels::ops_loops" => assert_eq!(counts, [("bb22".to_string(), 7)]),
            "kernels::chacha20::block_words" => assert_eq!(counts, [("inl.0.bb5".to_string(), 10)]),
            "kernels::chacha20::block" => {
                assert_eq!(counts, [("inl.1.inl.0.bb5".to_string(), 10)]);
            }
            "kernels::chacha20::rounds" => assert_eq!(counts, [("bb5".to_string(), 10)]),
            "suite::checksum::crc32c_word" => assert_eq!(counts, [("bb5".to_string(), 32)]),
            "suite::arith::gcd" => {
                assert_eq!((l.trips.len(), counts.len()), (35, 35));
                assert_eq!(
                    l.whole.as_ref().map(|w| (w.n, w.steps.len())),
                    Some((95, 34))
                );
            }
            other => panic!("unexpected rv32im function {other}"),
        }
    }
}

/// With Z3: each fact of two words that `l`'s counts rest on (#463)
/// proves, assuming the fact before it, and the same fact one tighter
/// (`2^(s - 1)`) is refuted, so the claim is no empty one. (The real
/// runs of crates/recant-lift/tests/trips_odd.rs refute each one too:
/// the run that passes `bb11~k` `34 - k` times starts it from a
/// difference of at least `2^(33 - k)`, below the sum of the fact at
/// `bb13~(k - 1)`.)
fn facts_prove(z3: &recant_smt::solver::Z3, f: &Func, l: &Lifted, name: &str) {
    let pairs = sums(l);
    recant_smt::cert_par::each(&pairs, |(fact, before)| {
        let c = lemma(f, l, fact, before.as_ref(), name).expect("built");
        let v = cert::prove(z3, &c).expect("ran");
        eprintln!("{name} {fact:?}: {:?}, rlimit {}", v.outcome, v.rlimit);
        assert_eq!(v.outcome, Outcome::Proved, "{name} {fact:?}");
        let less = Sum {
            s: fact.s - 1,
            ..fact.clone()
        };
        let c = lemma(f, l, &less, before.as_ref(), name).expect("built");
        let v = cert::prove(z3, &c).expect("ran");
        eprintln!("{name} {fact:?} one tighter: rlimit {}", v.rlimit);
        assert!(matches!(v.outcome, Outcome::Refuted(_)), "{name} {less:?}");
    });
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
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_each_copy_of_a_counted_block_states_the_count_its_certificate_proves() {
    let lift = |text: &str, path: &str| {
        let sym = llvm_ir::defines(text)
            .into_iter()
            .find(|s| demangled(s) == path)
            .unwrap_or_else(|| panic!("{path} is defined"));
        recant_lift::lift(text, &sym).expect("lifts")
    };
    let ops = lift(ir::ir_host(), "kernels::ops_loops");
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

/// The instructions that test fact `f` ([`lemma_func`]'s check,
/// written out here): `a + b <u 2^s` in 64 bits, bit 0 of `a & b` set,
/// both, frozen; the last one is `fact.holds.<at>`.
fn check(f: &Sum) -> Vec<Ins> {
    let n = |x: &str| format!("fact.{x}.{}", f.at);
    let local = |x: &str| Arg::Local(x.to_string());
    let ins = |x: &str, width, kind| Ins {
        name: Some(n(x)),
        width,
        kind,
    };
    let bin = |op: &str, a, b| Kind::Bin {
        op: op.to_string(),
        flags: Vec::new(),
        a,
        b,
    };
    let icmp = |pred: &str, w, a, b| Kind::Icmp {
        pred: pred.to_string(),
        samesign: false,
        w,
        a,
        b,
    };
    let zext = |a: &str| Kind::Cast {
        op: "zext".to_string(),
        flags: Vec::new(),
        from: 32,
        a: local(a),
    };
    let bound = Arg::Int(1u64 << f.s);
    vec![
        ins("a", 64, zext(&f.a)),
        ins("b", 64, zext(&f.b)),
        ins("sum", 64, bin("add", local(&n("a")), local(&n("b")))),
        ins("below", 1, icmp("ult", 64, local(&n("sum")), bound)),
        ins("both", 32, bin("and", local(&f.a), local(&f.b))),
        ins("bit", 32, bin("and", local(&n("both")), Arg::Int(1))),
        ins("odd", 1, icmp("ne", 32, local(&n("bit")), Arg::Int(0))),
        ins(
            "both.odd",
            1,
            bin("and", local(&n("below")), local(&n("odd"))),
        ),
        ins("holds", 1, Kind::Freeze(local(&n("both.odd")))),
    ]
}

/// The facts of two words that `gcd`'s counts rest on (#463): from the
/// first, `u + v < 2^33` where `bb11~0` leaves, each one assumes the one
/// before it (one copy back, `s` one more), and the count of `bb11~k`
/// assumes the fact where `bb11~(k - 1)` leaves. In each fact's lemma
/// function ([`lemma_func`]), the new block before the fact's block
/// computes [`check`] of the fact (its sum's bound and both words odd)
/// and branches on its frozen result, to the fact's block or past an
/// unrolling; every edge into the fact's block comes from it; and the
/// block of the fact before it starts with [`check`] of that fact, its
/// own bound, then `llvm.assume` of it. A bound past a 64-bit constant
/// is refused by name. The first and the last fact's lemmas encode.
/// Light: no Z3.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_each_fact_assumes_the_one_before_it() {
    let sym = llvm_ir::defines(suite::ir())
        .into_iter()
        .find(|s| demangled(s) == "suite::arith::gcd")
        .expect("gcd is defined");
    let l = recant_lift::lift(suite::ir(), &sym).expect("lifts");
    let f = llvm_ir::read(suite::ir(), &sym).expect("read");
    let fact = |j: u32| Sum {
        a: format!("u.sroa.0.2.ph~{j}"),
        b: format!("v.sroa.0.1~{j}"),
        at: format!("bb13~{j}"),
        s: 33 - j,
    };
    let want: Vec<(Sum, Option<Sum>)> = (0..32)
        .map(|j| (fact(j), j.checked_sub(1).map(fact)))
        .collect();
    assert_eq!(sums(&l), want);
    for k in 0..33 {
        let rest = if k >= 3 { vec![fact(k - 1)] } else { vec![] };
        assert_eq!(rests(&l, &format!("bb11~{k}")), rest, "bb11~{k}");
    }
    assert_eq!(rests(&l, "bb8"), vec![]);
    for (fact, before) in &want {
        let g = lemma_func(&f, &l, fact, before.as_ref()).expect("built");
        let blk = |label: &str| {
            let b = g.blocks.iter().find(|b| b.label == label);
            b.unwrap_or_else(|| panic!("no block `%{label}`"))
        };
        let (at, head) = (&fact.at, format!("fact.{}", fact.at));
        let fail = format!("fact.fail.{at}");
        let holds = Arg::Local(format!("fact.holds.{at}"));
        assert_eq!(blk(&head).insts, check(fact), "{fact:?}");
        let term = Term::CondBr(holds, at.clone(), fail.clone());
        assert_eq!(blk(&head).term, term, "{fact:?}");
        assert_eq!(blk(&fail).term, Term::Beyond);
        for b in g.blocks.iter().filter(|b| b.label != head) {
            let into = match &b.term {
                Term::Br(t) => t == at,
                Term::CondBr(_, t, e) => t == at || e == at,
                Term::Ret(_) | Term::Beyond => false,
            };
            assert!(!into, "`%{}` jumps to `%{at}`", b.label);
        }
        if let Some(p) = before {
            let mut assumed = check(p);
            let holds = Arg::Local(format!("fact.holds.{}", p.at));
            assumed.push(Ins {
                name: None,
                width: 0,
                kind: Kind::Assume(holds),
            });
            let insts = &blk(&p.at).insts;
            assert_eq!(insts[..assumed.len()], assumed[..], "{p:?}");
        }
    }
    let wide = Sum { s: 64, ..fact(0) };
    let refused = lemma_func(&f, &l, &wide, None).expect_err("2^64");
    assert!(refused.contains("is no 64-bit constant"), "{refused}");
    for (fact, before) in [&want[0], &want[31]] {
        lemma(&f, &l, fact, before.as_ref(), "gcd").expect("encoded");
    }
}
