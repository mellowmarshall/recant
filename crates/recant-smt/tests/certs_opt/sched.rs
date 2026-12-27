//! Live Z3 `QF_BV` equivalence certificates (`recant_smt::rewrite_cert::rewrite`)
//! for Pass 3, slices 1 to 3 reversible R-MIR DAG scheduling
//! (`recant_opt::sched`, issues #879, #909, #920, #27, #36, #12).
//!
//! A changed block that holds a call is certified with its callees inlined
//! (`recant_smt::rmir::encode`): Pass 3 slice 2 moves updates across calls
//! by exact callee footprints, which the rewrite certificate's opaque call
//! outcomes (every slot havocked) cannot see.
//!
//! A changed assertion-diamond chain (Pass 3 slice 3, #920) moves updates
//! between blocks, so it is certified as one standalone procedure (its
//! blocks and arms, entered at its first head and left at its last tail):
//! from the same free store (and, with memory or flag instructions, the same
//! free data memory and its entry park flags: `QF_ABV`), both chains end or
//! stop alike, with the same stop code and, when they end, the same words,
//! flags, and memory. Callees are inlined; a chain whose callee holds a loop
//! is cut at its calls instead, one certificate per piece (a call's outcome
//! is a function of its words, so equal pieces give equal chains).
//!
//! - Tier 1 builds and validates balanced `QF_BV` certificates for every Pass 3
//!   scheduled real program without invoking Z3.
//! - Tier 3 (`#[ignore = "needs Z3: scripts/smt/setup.sh"]`, automatically
//!   selected by `scripts/ship/tier3-solver.sh`) proves every changed block of
//!   every Pass 3 scheduled real program in live Z3 (`UNSAT`) and refutes real
//!   dependency-breaking schedule mutations (`SAT` + concrete counterexample
//!   confirmed by the R-MIR interpreter).

use crate::pebble::pebble_fixtures;
use crate::proof_helpers::prove_all;
use crate::rewrite::{certs, changed_by};
use crate::support::opt_programs::Real;
use crate::support::z3;
use recant_lift_kernels::crc32::POLY;
use recant_mir::interp::run;
use recant_mir::ir::{Block, Dir, Expr, FlagOp, Instr, Link, Module, Proc, Value};
use recant_mir::wf;
use recant_opt::sched::calls::Footprints;
use recant_opt::sched::dag::{Dag, HazardKind};
use recant_opt::sched::guards::{self, Chain};
use recant_opt::sched::schedule;
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::machine::{self, Mem};
use recant_smt::model::Val;
use recant_smt::rmir::{EncodeError, Start, Target, encode, encode_machine};
use recant_smt::smtlib::{Script, Sort, and, app, eq, not};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");

/// #44 Stdlib v0 kernels (Pass 3 slice 2, #909).
const STDLIB: [(&str, &str); 5] = [
    (
        "crc32_byte",
        include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc"),
    ),
    (
        "siphash_round",
        include_str!("../../../../spec/lang/examples/scoped/siphash_round.rc"),
    ),
    (
        "pid_struct",
        include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc"),
    ),
    (
        "fir_array",
        include_str!("../../../../spec/lang/examples/scoped/fir_array.rc"),
    ),
    (
        "popcount",
        include_str!("../../../../spec/lang/examples/scoped/popcount.rc"),
    ),
];

/// Two independent RFC 8439 ChaCha20 quarter rounds in one block (column ILP).
const DUAL_CHACHA_QR: &str = include_str!("../../../recant-opt/tests/fixtures/dual_chacha_qr.rc");

fn lowered(src: &str) -> Module {
    let parsed = recant_syntax::parse(src).expect("parses");
    recant_mir::lower::lower(&parsed).expect("lowers")
}

/// Real CRC-32 bit-step kernel reused from single-source `pebble_fixtures::step`.
fn crc_step_module() -> Module {
    recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses crc step")
}

/// Every real program (from `opt_programs::real_programs()` plus the dual-lane
/// ChaCha20 quarter round and CRC-32 step) changed by `recant_opt::sched::schedule`.
fn scheduled_changed() -> Vec<(String, Module, Module)> {
    let mut out: Vec<(String, Module, Module)> = changed_by(&|m| schedule(m).0)
        .into_iter()
        .map(|(p, o): (Real, Module)| (p.name, p.module, o))
        .collect();
    for (name, orig) in [
        ("dual_chacha_qr".to_string(), lowered(DUAL_CHACHA_QR)),
        ("crc_step".to_string(), crc_step_module()),
    ] {
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name} must be scheduled");
        out.push((name, orig, sched_mod));
    }
    out
}

fn balanced_parens(s: &str) -> bool {
    let mut depth = 0i64;
    for line in s.lines() {
        if line.trim_start().starts_with(';') {
            continue;
        }
        for ch in line.chars() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    depth == 0
}

fn rewrite_val(e: &mut Expr, from: Value, to: Value) {
    match e {
        Expr::Lit(_) => {}
        Expr::Val(v) => {
            if *v == from {
                *v = to;
            }
        }
        Expr::Bin(_, a, b) => {
            rewrite_val(a, from, to);
            rewrite_val(b, from, to);
        }
        Expr::Not(a) | Expr::Shift(_, a, _) => rewrite_val(a, from, to),
        Expr::Wide(_, args) => args.iter_mut().for_each(|a| rewrite_val(a, from, to)),
    }
}

/// Real dependency-breaking mutation: swap two adjacent `Instr::Update`s
/// (`idx` writes `dst0` from `src0`; `idx + 1` reads `dst0` in its operand `e`
/// — a RAW hazard) while rewiring `idx + 1`'s read from `dst0` to `src0` so
/// the mutated block stays well formed (`wf::check` passes) while violating
/// the true RAW dependence.
fn break_raw_dependence(orig: &Module, proc_idx: Option<usize>, idx: usize) -> Module {
    let mut bad = orig.clone();
    let proc = match proc_idx {
        Some(i) => &mut bad.procs[i],
        None => &mut bad.main,
    };
    let blk = Arc::make_mut(&mut proc.blocks[0]);
    let (src0, dst0) = match &blk.body[idx] {
        Instr::Update { src, dst, .. } => (*src, *dst),
        other => panic!("expected Update at {idx}, got {other:?}"),
    };
    if let Instr::Update { e, .. } = &mut blk.body[idx + 1] {
        assert!(
            e.reads(dst0),
            "expected RAW read of {dst0:?} at {}",
            idx + 1
        );
        rewrite_val(e, dst0, src0);
    } else {
        panic!("expected Update at {}", idx + 1);
    }
    blk.body.swap(idx, idx + 1);
    bad
}

fn cex_head_words(cex: &[(String, Val)], n: usize) -> Vec<u32> {
    (0..n)
        .map(|i| {
            let key = format!("h{i}");
            let (_, val) = cex.iter().find(|(k, _)| k == &key).expect("h_i in cex");
            match val {
                Val::Bv(v) => *v as u32,
                other => panic!("expected Bv for {key}, got {other:?}"),
            }
        })
        .collect()
}

fn has_call(b: &Block) -> bool {
    b.body.iter().any(|i| matches!(i, Instr::Call { .. }))
}

/// Pass 3 certificates of `after` against `before`, one per changed block:
/// the rewrite certificate for call-free blocks, the inlined-call
/// certificate for blocks that hold a call.
fn pass3_certs(before: &Module, after: &Module, name: &str) -> Vec<Certificate> {
    let mut plain = before.clone();
    let mut out = Vec::new();
    let procs = |m: &Module| m.procs.iter().chain([&m.main]).cloned().collect::<Vec<_>>();
    let (pa, pb) = (procs(before), procs(after));
    for (k, (p, q)) in pa.iter().zip(&pb).enumerate() {
        let mut chained = HashSet::new();
        for chain in guards::chains(p) {
            chained.extend(chain.members.iter().copied());
            if chain.members.iter().any(|&b| p.blocks[b] != q.blocks[b]) {
                let cname = format!("{name} {} chain b{}", p.name, chain.members[0]);
                out.extend(chain_certs(before, after, (p, q), &chain, &cname));
            }
        }
        for (bi, (x, y)) in p.blocks.iter().zip(&q.blocks).enumerate() {
            if x == y || chained.contains(&bi) {
                continue;
            }
            if has_call(x) {
                let cname = format!("{name} {} b{bi} inlined", p.name);
                out.push(inlined_cert(before, after, x, y, &cname));
            } else {
                let target = match plain.procs.get_mut(k) {
                    Some(t) => t,
                    None => &mut plain.main,
                };
                target.blocks[bi] = y.clone();
            }
        }
    }
    if plain != *before {
        out.extend(certs(before, &plain, name));
    }
    out
}

/// Two-lane ARX kernel with four pure `mix` calls and independent whitening
/// chains (Pass 3 slice 2, #909, end-to-end case).
const MULTI_CALL_ARX: &str = include_str!("../../../recant-opt/tests/fixtures/multi_call_arx.rc");

/// Every #44 stdlib kernel and the multi-call fixture with its Pass 3
/// schedule, and how many blocks changed.
fn scheduled_stdlib() -> Vec<(&'static str, Module, Module, usize)> {
    STDLIB
        .iter()
        .chain(&[("multi_call_arx", MULTI_CALL_ARX)])
        .map(|&(name, src)| {
            let orig = lowered(src);
            let (sched_mod, rep) = schedule(&orig);
            (name, orig, sched_mod, rep.blocks_changed)
        })
        .collect()
}

fn rename_expr_use(e: &mut Expr, from: Value, to: Value) {
    rewrite_val(e, from, to);
}

/// Every consumed or read use of `from` in `ins` becomes `to`.
fn rename_use(ins: &mut Instr, from: Value, to: Value) {
    let sw = |v: &mut Value| {
        if *v == from {
            *v = to;
        }
    };
    match ins {
        Instr::Update { src, e, .. } => {
            sw(src);
            rename_expr_use(e, from, to);
        }
        Instr::Mem { src, addr, .. } => {
            sw(src);
            rename_expr_use(addr, from, to);
        }
        Instr::Flag { src, .. } => sw(src),
        Instr::Swap { src, .. } => {
            sw(&mut src.0);
            sw(&mut src.1);
        }
        Instr::Call { args, .. } => args.edit(|l| l.iter_mut().for_each(sw)),
    }
}

/// Real soundness mutation: hoist update `j` (which consumes the result of
/// the call at `call` for a slot that call WRITES) above the call, rewiring
/// SSA so the mutated block stays well formed: the update now consumes the
/// call's argument, the call consumes the update's result, and the
/// update's old consumer takes the call's result.
fn hoist_over_call(orig: &Module, proc: usize, call: usize, j: usize) -> Module {
    let mut bad = orig.clone();
    let blk = Arc::make_mut(&mut bad.procs[proc].blocks[0]);
    let (dst, src) = match &blk.body[j] {
        Instr::Update { dst, src, e, .. } => {
            assert!(matches!(e, Expr::Lit(_)), "operand reads no call result");
            (*dst, *src)
        }
        other => panic!("expected Update at {j}, got {other:?}"),
    };
    let Instr::Call { args, results, .. } = &mut blk.body[call] else {
        panic!("expected Call at {call}");
    };
    let s = results
        .iter()
        .position(|r| r == src)
        .expect("update consumes a call result");
    let arg = args.at(s);
    args.edit(|l| l[s] = dst);
    if let Instr::Update { src: js, .. } = &mut blk.body[j] {
        *js = arg;
    }
    for ins in blk.body.iter_mut().skip(j + 1) {
        rename_use(ins, dst, src);
    }
    let moved = blk.body.remove(j);
    blk.body.insert(call, moved);
    bad
}

fn assert_valid_rewrite_certs(cs: &[Certificate]) {
    for c in cs {
        assert_eq!(c.claim, Claim::Rewrite, "{}", c.name);
        // A chain with memory or flag instructions declares the data memory.
        let abv = c.name.contains(" chain ") && c.query.starts_with("(set-logic QF_ABV)\n");
        assert!(
            abv || c.query.starts_with("(set-logic QF_BV)\n"),
            "{}",
            c.name
        );
        assert_eq!(c.query.matches("(check-sat)\n").count(), 2, "{}", c.name);
        assert!(balanced_parens(&c.query), "{}: unbalanced parens", c.name);
    }
}

/// Tier 1 (no Z3): representative real Pass 3 scheduled programs generate
/// well-formed, balanced `QF_BV` `Claim::Rewrite` certificates without
/// invoking Z3 or re-lifting the full `real_programs()` corpus in Tier 1.
#[test]
fn pass3_scheduled_real_programs_generate_valid_qf_bv_rewrite_certificates() {
    let mut total_certs = 0usize;
    for (name, orig) in [
        ("dual_chacha_qr", lowered(DUAL_CHACHA_QR)),
        ("crc_step", crc_step_module()),
        ("expressions", lowered(EXPRESSIONS)),
    ] {
        let (sched_mod, rep) = schedule(&orig);
        assert!(rep.blocks_changed > 0, "{name} must be scheduled");
        let cs = certs(&orig, &sched_mod, &format!("{name} pass3"));
        assert!(!cs.is_empty(), "{name}: expected >=1 changed-block cert");
        assert_valid_rewrite_certs(&cs);
        total_certs += cs.len();
    }
    assert!(total_certs >= 3);
}

/// Tier 3 (live Z3): every changed block of every Pass 3 scheduled real
/// program proves exact `QF_BV` equivalence (`UNSAT`) against its original.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_pass3_scheduled_real_program_proves_equiv_in_z3() {
    let changed = scheduled_changed();
    assert!(
        changed.len() >= 3,
        "expected >=3 real programs changed by Pass 3, got {}",
        changed.len()
    );
    let all: Vec<Certificate> = recant_smt::cert_par::each(&changed, |(name, orig, sched_mod)| {
        pass3_certs(orig, sched_mod, &format!("{name} pass3"))
    })
    .into_iter()
    .flatten()
    .collect();
    assert_valid_rewrite_certs(&all);
    let proved = prove_all("pass3-sched", &all, &|_, _| String::new());
    assert_eq!(proved, all.len());
    println!(
        "pass3-sched Z3 PROVED: {} real programs, {} changed blocks",
        changed.len(),
        proved
    );
}

/// Tier 3 (live Z3): real dependency-breaking schedule mutations on
/// `chacha_quarter_round.rc` (`d ^= a` moved before `a += b`) and
/// `linear_layer.rc` (`x1 ^= x0 ^ x2` moved before `x2 rotl= 3`) are refuted
/// by Z3 with concrete counterexamples confirmed by the R-MIR interpreter.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn dependency_breaking_schedule_mutations_are_refuted_by_z3() {
    let solver = z3();

    // 1. ChaCha20 quarter round: break RAW on `a` between instr 0 (`a += b`) and 1 (`d ^= a`).
    let chacha_orig = lowered(CHACHA_QR);
    let chacha_bad = break_raw_dependence(&chacha_orig, None, 0);
    let cs1 = certs(&chacha_orig, &chacha_bad, "chacha-raw-break");
    assert_eq!(cs1.len(), 1);
    let v1 = cert::prove(&solver, &cs1[0]).expect("decided");
    let Outcome::Refuted(cex1) = v1.outcome else {
        panic!(
            "expected Refuted for ChaCha RAW break, got {:?}",
            v1.outcome
        );
    };
    let st1 = cex_head_words(&cex1, chacha_orig.vars.len());
    let (ca1, cb1) = (
        wf::check(&chacha_orig).expect("wf"),
        wf::check(&chacha_bad).expect("wf"),
    );
    assert_ne!(
        run(&ca1, Dir::Forward, 4, 0, &st1),
        run(&cb1, Dir::Forward, 4, 0, &st1),
        "interpreter confirms ChaCha RAW counterexample {st1:x?}"
    );

    // 2. Serpent linear layer (`lt`, proc 0): break RAW on `x2` between instr 1 (`x2 rotl= 3`)
    // and instr 2 (`x1 ^= x0 ^ x2`).
    let lin_orig = lowered(LINEAR_LAYER);
    let lin_bad = break_raw_dependence(&lin_orig, Some(0), 1);
    let cs2 = certs(&lin_orig, &lin_bad, "linear-layer-raw-break");
    assert_eq!(cs2.len(), 1);
    let v2 = cert::prove(&solver, &cs2[0]).expect("decided");
    let Outcome::Refuted(cex2) = v2.outcome else {
        panic!(
            "expected Refuted for linear_layer RAW break, got {:?}",
            v2.outcome
        );
    };
    let st2 = cex_head_words(&cex2, lin_orig.vars.len());
    let (ca2, cb2) = (
        wf::check(&lin_orig).expect("wf"),
        wf::check(&lin_bad).expect("wf"),
    );
    assert_ne!(
        run(&ca2, Dir::Forward, 4, 0, &st2),
        run(&cb2, Dir::Forward, 4, 0, &st2),
        "interpreter confirms linear_layer RAW counterexample {st2:x?}"
    );

    println!("pass3-sched Z3 REFUTED: chacha RAW cex={st1:x?}, linear_layer RAW cex={st2:x?}");
}

/// Changed blocks outside assertion-diamond chains, and changed chains, of
/// `after` against `before`.
fn changed_units(before: &Module, after: &Module) -> (usize, usize) {
    let (mut blocks, mut chains) = (0usize, 0usize);
    for (p, q) in before
        .procs
        .iter()
        .chain([&before.main])
        .zip(after.procs.iter().chain([&after.main]))
    {
        let mut chained = HashSet::new();
        for chain in guards::chains(p) {
            chained.extend(chain.members.iter().copied());
            chains += usize::from(chain.members.iter().any(|&b| p.blocks[b] != q.blocks[b]));
        }
        blocks += (0..p.blocks.len())
            .filter(|b| !chained.contains(b) && p.blocks[*b] != q.blocks[*b])
            .count();
    }
    (blocks, chains)
}

/// Tier 1 (no Z3): every Pass 3 scheduled #44 stdlib kernel generates
/// well-formed `QF_BV` certificates for each changed block (inlined-call for
/// `siphash_round`'s `sip_round`, whose updates move across `arx_add` calls)
/// and each changed assertion-diamond chain (`QF_ABV` with memory).
#[test]
fn pass3_scheduled_stdlib_kernels_generate_valid_qf_bv_certificates() {
    let mut total = 0usize;
    for (name, orig, sched_mod, changed) in scheduled_stdlib() {
        let cs = pass3_certs(&orig, &sched_mod, &format!("{name} pass3"));
        let (blocks, chains) = changed_units(&orig, &sched_mod);
        let chain_certs = cs.iter().filter(|c| c.name.contains(" chain ")).count();
        assert_eq!(
            cs.len() - chain_certs,
            blocks,
            "{name}: one per changed block"
        );
        assert!(
            chain_certs >= chains && (chains == 0) == (chain_certs == 0),
            "{name}"
        );
        assert_eq!(
            blocks + chains == 0,
            changed == 0,
            "{name}: changed blocks covered"
        );
        println!(
            "pass3-sched {name}: {changed} changed blocks -> {blocks} block certificates, \
             {chains} chains -> {chain_certs} chain certificates"
        );
        assert_valid_rewrite_certs(&cs);
        if name == "multi_call_arx" {
            assert_eq!(cs.len(), 1);
            assert!(cs[0].name.ends_with("main b0 inlined"), "{}", cs[0].name);
        }
        total += cs.len();
    }
    assert!(
        total >= 2,
        "expected siphash_round and multi_call_arx blocks"
    );
}

/// Tier 3 (live Z3): every changed block of every Pass 3 scheduled #44 stdlib
/// kernel proves exact `QF_BV` equivalence (`UNSAT`) with callees inlined.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_pass3_scheduled_stdlib_kernel_proves_equiv_in_z3() {
    let all: Vec<Certificate> = scheduled_stdlib()
        .iter()
        .flat_map(|(name, orig, sched_mod, _)| {
            pass3_certs(orig, sched_mod, &format!("{name} pass3"))
        })
        .collect();
    assert!(!all.is_empty());
    assert_valid_rewrite_certs(&all);
    assert!(all.iter().any(|c| c.name.starts_with("multi_call_arx")));
    let proved = prove_all("pass3-sched-stdlib", &all, &|_, _| String::new());
    assert_eq!(proved, all.len());
    println!("pass3-sched-stdlib Z3 PROVED: {proved} changed blocks");
}

/// Tier 3 (live Z3): hoisting `st.v0 rotl= 16` above `call arx_add(st.v0,
/// st.v1)`, which WRITES `st.v0`, in `siphash_round.rc`'s `sip_round` is a WAW
/// violation the exact-footprint DAG rejects, and Z3 refutes it with a
/// counterexample the R-MIR interpreter confirms.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn moving_an_update_across_a_call_that_writes_its_slot_is_refuted_by_z3() {
    let sip = lowered(STDLIB[1].1);
    let round = 4usize;
    let blk = &sip.procs[round].blocks[0];
    assert_eq!(sip.procs[round].name, "sip_round__st");

    // The scheduler's DAG rejects this order (WAW on `st.v0` across the call).
    let dag = Dag::build(blk, &Footprints::of(&sip));
    let mut order: Vec<usize> = (0..blk.body.len()).collect();
    order.remove(3);
    order.insert(0, 3);
    let err = dag.verify_order(&order).expect_err("WAW across call");
    assert_eq!(err.kind, Some(HazardKind::Waw));

    let bad = hoist_over_call(&sip, round, 0, 3);
    let cb = wf::check(&bad).expect("mutated module stays well formed");
    let ca = wf::check(&sip).expect("wf");
    let c = inlined_cert(
        &sip,
        &bad,
        blk,
        &bad.procs[round].blocks[0],
        "sip_round call-waw-break",
    );
    assert!(c.query.starts_with("(set-logic QF_BV)\n"));
    let v = cert::prove(&z3(), &c).expect("decided");
    let Outcome::Refuted(cex) = v.outcome else {
        panic!(
            "expected Refuted for the call WAW break, got {:?}",
            v.outcome
        );
    };
    let st = cex_head_words(&cex, sip.vars.len());
    let (ra, rb) = (
        run(&ca, Dir::Forward, 8, 8, &st),
        run(&cb, Dir::Forward, 8, 8, &st),
    );
    assert_ne!(
        ra, rb,
        "interpreter confirms call WAW counterexample {st:x?}"
    );
    let (mba, mbb) = (
        block_module(&sip, blk),
        block_module(&bad, &bad.procs[round].blocks[0]),
    );
    let (ba, bb) = (wf::check(&mba).expect("wf"), wf::check(&mbb).expect("wf"));
    assert_ne!(
        run(&ba, Dir::Forward, 4, 0, &st),
        run(&bb, Dir::Forward, 4, 0, &st),
        "the block alone differs on {st:x?}"
    );
    println!("pass3-sched Z3 REFUTED: sip_round call WAW cex={st:x?}");
}

#[path = "sched_segments.rs"]
mod segments;
use segments::{block_module, chain_certs, inlined_cert};
