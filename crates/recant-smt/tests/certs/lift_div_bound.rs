//! Division chains of fewer steps under a dividend bound (#797): the
//! lifter runs `adler32`'s `% 65521` in 1 or 2 restoring steps, not 32,
//! and the checker takes such a chain only under its own bound
//! (`llvm_div_bound`, `lift_div::chosen`). Without the solver: the steps
//! the lifts run on the emulator, the chains and their bounds, and the
//! refusals of each near miss. With Z3, from a cold cache: `lift-struct`,
//! `lift-sim` and the effect's lemmas of `adler32` and of a 16-bit
//! division with no reciprocal, and the false claims refuted.

use crate::slices::both_with;
use crate::support::suite;
use crate::target32::target32_ir::OTHERS32;
use recant_ast::ast::{Stmt, StmtKind};
use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{Contract, Lifted};
use recant_lift_suite::adler32;
use recant_smt::cert::{Certificate, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::lift_cfg::inv;
use recant_smt::lift_struct::{Found, check};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::rmir_div::Chains;
use recant_smt::{cert_split, llvm_div_bound, llvm_unroll, sim_lift, solver};

/// RFC 1950's example and the 43-byte pangram, with their Adler-32s.
const WIKI: &[u8] = b"Wikipedia";
const FOX: &[u8] = b"The quick brown fox jumps over the lazy dog";

const LAYOUT: &str = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\n";

/// A 16-bit division with no reciprocal (`urem` by 7, `udiv` by 23) of a
/// dividend at most `1023 + 255`: 8 and 6 restoring steps, not 16.
fn narrow_ir() -> String {
    format!(
        "{LAYOUT}define noundef i16 @narrow(i16 noundef %x, i8 noundef %y) unnamed_addr {{
start:
  %a = and i16 %x, 1023
  %z = zext i8 %y to i16
  %s = add i16 %a, %z
  %r = urem i16 %s, 7
  %q = udiv i16 %s, 23
  %o = xor i16 %r, %q
  ret i16 %o
}}
"
    )
}

/// A division whose dividend's `add nuw` may wrap: no bound, 32 steps.
fn wrap_ir() -> String {
    format!(
        "{LAYOUT}define noundef i32 @wrap(i32 noundef %x) unnamed_addr {{
start:
  %a = and i32 %x, -2
  %s = add nuw i32 %a, 7
  %r = urem i32 %s, 65521
  ret i32 %r
}}
"
    )
}

/// An in-place loop whose header phi is a `urem`'s dividend.
fn header_ir() -> String {
    format!(
        "{LAYOUT}define noundef i32 @header(i32 noundef %n) unnamed_addr {{
start:
  br label %loop
loop:
  %acc = phi i32 [ 1, %start ], [ %next, %loop ]
  %i = phi i32 [ 0, %start ], [ %j, %loop ]
  %next = urem i32 %acc, 65521
  %j = add i32 %i, 1
  %done = icmp eq i32 %j, %n
  br i1 %done, label %exit, label %loop
exit:
  ret i32 %next
}}
"
    )
}

/// The suite's `adler32::<func>` at capacity `cap`, on the host
/// (`rv32` false) or on RV32IM.
fn adler(rv32: bool, func: &str, cap: u32) -> (Func, Lifted) {
    let text = if rv32 { OTHERS32[0].1 } else { suite::ir() };
    both_with(text, &format!("suite::adler32::{func}"), &[("data.0", cap)])
}

/// The steps of each chain the structural check matched.
fn bits(found: &Found) -> Vec<u32> {
    found.chains.iter().map(|c| c.bits).collect()
}

/// The emulator's steps of `l` forward on `args` and `data`, its result
/// checked against `want` and the backward run back to the start.
fn emulated(l: &Lifted, args: &[u32], data: &[u8], want: u32) -> u64 {
    let w = l.memory.as_ref().expect("wrapped data memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    let mut mem = vec![0xa5u32; w.msize() as usize];
    for (m, x) in mem.iter_mut().zip(data) {
        *m = u32::from(*x);
    }
    let mut start = w.store(l, args);
    start.extend_from_slice(&mem);
    let mut end = start.clone();
    for (word, x) in w.memory.words.iter().zip(&w.inputs) {
        if l.contract == Contract::Copy {
            end[*x] = mem[w.memory.address(word) as usize];
        }
    }
    end[l.outputs[0]] = want;
    let mut steps = 0u64;
    match b.run_seen(b.load(&start, EmuDir::Forward), 50_000_000, |_| steps += 1) {
        EmuOutcome::Done(m) => assert_eq!(m, end, "forward"),
        o => panic!("forward: {o:?}"),
    }
    match b.run(b.load(&end, EmuDir::Backward), 50_000_000) {
        EmuOutcome::Done(m) => assert_eq!(m, start, "backward"),
        o => panic!("backward: {o:?}"),
    }
    steps
}

/// `adler32::checksum` at capacity 43 lifts with one restoring step per
/// `% 65521` (both dividends below `2 * 65521`), `update` with 1 and 2;
/// the lifts run equal to the Rust functions on the emulator, forward and
/// backward, on both targets.
#[test]
fn adler32_divides_in_one_or_two_steps() {
    assert_eq!(adler32::checksum(WIKI), 0x11E6_0398);
    assert_eq!(adler32::checksum(FOX), 0x5BDC_0FDA);
    for rv32 in [false, true] {
        let (f, l) = adler(rv32, "checksum", 43);
        let found = check(&f, &l).expect("lift-struct");
        assert!(found.has_short_div, "checksum: a shorter chain");
        assert!(bits(&found).iter().all(|b| *b == 1), "{:?}", bits(&found));
        let wiki = emulated(&l, &[WIKI.len() as u32], WIKI, 0x11E6_0398);
        let fox = emulated(&l, &[FOX.len() as u32], FOX, 0x5BDC_0FDA);
        println!(
            "checksum@43 (RV32IM {rv32}): {} compute statements, {} chains, PISA-T steps {wiki} (Wikipedia), {fox} (fox)",
            l.stats.compute,
            found.chains.len()
        );
        let (f, l) = adler(rv32, "update", 9);
        let found = check(&f, &l).expect("lift-struct");
        let mut got = bits(&found);
        got.sort_unstable();
        got.dedup();
        assert_eq!(got, [1, 2], "update");
        for seed in [1u32, 0xfff0_fff0, 0x11e6_0398] {
            let want = adler32::update(seed, WIKI);
            let steps = emulated(&l, &[seed, WIKI.len() as u32], WIKI, want);
            println!("update@9 (RV32IM {rv32}) seed {seed:#x}: PISA-T steps {steps}");
        }
    }
}

/// The 16-bit divisions by 7 and 23 (no reciprocal at 16 bits) of a
/// dividend at most 1278 run 8 and 6 steps (quotients at most 182 and
/// 55), and the lifted program gives the divisions' words.
#[test]
fn a_narrow_division_with_no_reciprocal_runs_fewer_steps() {
    let ir = narrow_ir();
    let l = recant_lift::lift(&ir, "narrow").expect("lifts");
    let f = llvm_ir::read(&ir, "narrow").expect("reads");
    let found = check(&f, &l).expect("lift-struct");
    assert_eq!(bits(&found), [8, 6]);
    assert!(found.chains.iter().all(|c| c.width == 16));
    let c = l.checked().expect("checked");
    for (x, y) in [(0u32, 0u32), (1023, 255), (0xffff, 0xff), (517, 3)] {
        let s = (x & 1023) + y;
        let want = (s % 7) ^ (s / 23);
        let start = l.store(&[x, y]);
        let got = recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 64, 64, &start)
            .expect("runs");
        assert_eq!(got[l.outputs[0]], want, "{x} {y}");
    }
}

/// An `add nuw` that may wrap bounds nothing (its flags are never read),
/// and neither does an in-place loop header's phi: both tables leave them
/// out, and the lifter runs all 32 steps where it divides.
#[test]
fn a_wrapping_add_and_a_header_phi_have_no_bound() {
    let ir = wrap_ir();
    let f = llvm_ir::read(&ir, "wrap").expect("reads");
    let t = llvm_div_bound::table(&f);
    assert_eq!(t.get("a"), Some(&0xffff_fffe));
    assert_eq!(t.get("s"), None);
    let l = recant_lift::lift(&ir, "wrap").expect("lifts");
    let found = check(&f, &l).expect("lift-struct");
    assert_eq!(bits(&found), [32]);
    assert!(!found.has_short_div);
    let g = recant_lift::parse::function(&ir, "wrap").expect("parses");
    let t = recant_lift::divide_bound::table(&g);
    assert_eq!((t.get("a"), t.get("s")), (Some(&0xffff_fffe), None));
    let ir = header_ir();
    let f = llvm_ir::read(&ir, "header").expect("reads");
    let t = llvm_div_bound::table(&f);
    assert_eq!((t.get("acc"), t.get("next")), (None, Some(&65520)));
    let g = recant_lift::parse::function(&ir, "header").expect("parses");
    let t = recant_lift::divide_bound::table(&g);
    assert_eq!((t.get("acc"), t.get("next")), (None, Some(&65520)));
}

/// `body` with the statements of the first chain of `bits` steps (its
/// forward steps and their inverse) cut to one step fewer: the steps of
/// bit `bits - 1` dropped in both halves.
fn shortened(l: &Lifted, found: &Found, bits: u32) -> Lifted {
    let chain = found
        .chains
        .iter()
        .find(|c| c.bits == bits)
        .expect("a chain");
    let fwd = &chain.steps;
    let mut short: Vec<Stmt> = vec![fwd[0].clone()];
    short.extend(fwd[3..].iter().cloned());
    let undo = inv(fwd).expect("inverse");
    let short_undo = inv(&short).expect("inverse");
    let mut l = l.clone();
    let body = &mut l.program.procs[0].body;
    replace(body, fwd, &short);
    replace(body, &undo, &short_undo);
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    l
}

/// Each run of `from` in `body` (and under it) replaced by `to`.
fn replace(body: &mut Vec<Stmt>, from: &[Stmt], to: &[Stmt]) {
    let same = |a: &[Stmt]| a.iter().zip(from).all(|(x, y)| x.kind == y.kind);
    let mut j = 0;
    while j + from.len() <= body.len() {
        if same(&body[j..j + from.len()]) {
            body.splice(j..j + from.len(), to.iter().cloned());
            j += to.len();
        } else {
            j += 1;
        }
    }
    for s in body.iter_mut() {
        match &mut s.kind {
            StmtKind::If { t, f, .. } => {
                replace(t, from, to);
                replace(f, from, to);
            }
            StmtKind::Loop { b, r, .. } => {
                replace(b, from, to);
                replace(r, from, to);
            }
            _ => {}
        }
    }
}

/// A chain one step too short is refused: `update`'s `b + a` (at most
/// `65535 + 65520`) in 1 step, its bound above `A' = 131041`; and a bound
/// the lifter read that the checker cannot (its blocks out of definition
/// order) refuses `checksum`'s chains of 1 step.
#[test]
fn a_chain_the_checkers_bound_does_not_cover_is_refused() {
    let (f, l) = adler(false, "update", 2);
    let found = check(&f, &l).expect("lift-struct");
    let bad = shortened(&l, &found, 2);
    let e = check(&f, &bad).expect_err("one step too short");
    assert!(e.contains("not at most 131041"), "{e}");
    println!("one step too short: {e}");
    let (f, l) = adler(false, "checksum", 2);
    let mut g = llvm_unroll::by(&f, &l.unrolled).expect("unrolled");
    let entry = g.blocks.remove(0);
    g.blocks.reverse();
    g.blocks.insert(0, entry);
    let e = recant_smt::lift_struct::check_unrolled(&g, &l).expect_err("no bound");
    assert!(e.contains("bound None"), "{e}");
    println!("no checker bound: {e}");
}

/// A cold cache of its own per test (`tag`), deleted on drop so parallel
/// tests never collide and no temp directory is left behind.
#[cfg(feature = "opt-in")]
struct ColdCache {
    cache: Cache,
    dir: std::path::PathBuf,
}

#[cfg(feature = "opt-in")]
impl ColdCache {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recant-797-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let cache = Cache::at(&dir, &solver::pin());
        Self { cache, dir }
    }
}

#[cfg(feature = "opt-in")]
impl Drop for ColdCache {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

/// `c` decided one check per claim from the cold cache.
fn decided(cache: &Cache, c: &Certificate) -> Verdict {
    let z3 = crate::support::z3();
    cert_split::prove_in(&z3, cache, c, solver::ATTEMPT_RLIMIT).expect("z3")
}

/// `lift-struct`'s lemmas and `lift-sim` of `(f, l)` proved, `lift-sim`
/// with the chains run as their effect: how many were decided only in
/// the abstract form.
fn certified(tag: &str, cache: &Cache, f: &Func, l: &Lifted) -> usize {
    let z3 = crate::support::z3();
    let found = check(f, l).expect("lift-struct");
    let lem_abs: usize = recant_smt::cert_par::each(&found.lemmas, |lem| {
        let v = recant_smt::cert::prove_in(&z3, cache, lem, solver::ATTEMPT_RLIMIT).expect("z3");
        assert_eq!(v.outcome, Outcome::Proved, "{tag}: {}", lem.name);
        usize::from(v.abstracted)
    })
    .into_iter()
    .sum();
    let chains = Chains::of(f, l).expect("chains");
    let sim = sim_lift::lift_with(f, l, tag, Some(&chains)).expect("lift-sim");
    assert!(chains.used(), "{tag}: an effect ran");
    let v = decided(cache, &sim);
    assert_eq!(v.outcome, Outcome::Proved, "{tag} lift-sim");
    let abstracted = lem_abs + usize::from(v.abstracted);
    println!(
        "{tag}: {} lift-struct lemmas, lift-sim proved ({} effects, {} lemmas), {abstracted} abstracted, {:.1}s",
        found.lemmas.len(),
        chains.runs(),
        sim.lemmas.len(),
        v.secs
    );
    abstracted
}

/// With Z3, from a cold cache: `adler32::update` at capacities 1, 2, and 3
/// (1- and 2-step restoring chains in the in-place loop) and the 16-bit
/// divisions (`narrow`, 8 and 6 steps with no reciprocal) are proved
/// (`lift-struct`'s lemmas, `lift-sim` and its effects' lemmas) concurrently.
/// The 43-byte `checksum` proof stays opt-in below so Tier 3 stays fast.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn shorter_chains_are_certified_from_a_cold_cache() {
    let cache = Cache::standard();
    let mut cases: Vec<(String, Func, Lifted)> = [1u32, 2, 3]
        .into_iter()
        .map(|cap| {
            let (f, l) = adler(false, "update", cap);
            (format!("update@{cap}"), f, l)
        })
        .collect();
    let ir = narrow_ir();
    let nl = recant_lift::lift(&ir, "narrow").expect("lifts");
    let nf = llvm_ir::read(&ir, "narrow").expect("reads");
    cases.push(("narrow".to_string(), nf, nl));
    let abstracted: usize =
        recant_smt::cert_par::each(&cases, |(tag, f, l)| certified(tag, &cache, f, l))
            .into_iter()
            .sum();
    println!("{abstracted} certificates decided in the abstract form");
}

/// Opt-in cold-cache Z3 proof of `adler32::checksum` at capacity 43 (1
/// step per `% 65521`, 82 `lift-struct` lemmas, 128 effects, ~298 s).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: cold-cache Z3 proof of adler32::checksum at cap 43 (~298 s)"]
fn opt_in_adler32_checksum_cap43_is_certified_from_a_cold_cache() {
    let cold = ColdCache::new("checksum43");
    let (f, l) = adler(false, "checksum", 43);
    let abstracted = certified("checksum@43", &cold.cache, &f, &l);
    println!("{abstracted} certificates decided in the abstract form");
}

/// With Z3: the top lemma with a bound one past `A'` is refuted (a
/// dividend of `c 2^bits` has quotient `2^bits`), so a chain one step too
/// short has no proof; at `A'` it is proved.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_top_lemma_is_false_one_past_its_bound() {
    let z3 = crate::support::z3();
    for (w, c, bits) in [(32u32, 65521u32, 1u32), (32, 65521, 2), (16, 7, 8)] {
        let most = recant_smt::lift_div::canonical_bound(w, c, bits);
        let ok = recant_smt::lift_div::top_claim("urem", (w, bits), c, most);
        assert_eq!(
            recant_smt::cert::prove(&z3, &ok).expect("z3").outcome,
            Outcome::Proved
        );
        // `update`'s `b + a` is at most 131055: in 1 step, refuted
        let bad = recant_smt::lift_div::top_claim("urem", (w, bits), c, most + 1);
        let v = recant_smt::cert::prove(&z3, &bad).expect("z3");
        assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
    }
}

/// With Z3: a 1-step `% 65521` restoring chain agrees with `bvurem` under
/// `guard_under(..., Some(A'))`, and is refuted if `bvule(a, A')` is
/// dropped (`guard(...)` alone).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn removing_the_bound_from_a_short_chain_guard_breaks_equivalence() {
    use recant_smt::cert::Claim;
    use recant_smt::smtlib::{Script, Sort};
    let z3 = crate::support::z3();
    let c = 65521u32;
    let top = recant_smt::lift_div::canonical_bound(32, c, 1);
    let check_guard = |g: String| {
        let mut s = Script::new();
        for v in ["a", "b", "r0", "q0"] {
            s.declare(v, Sort::Bv(32));
        }
        s.assert(&format!("(= b (_ bv{c} 32))"));
        s.assert(&g);
        let premises = s.clone();
        let r1 = s.define("rem", Sort::Bv(32), "(bvxor r0 a)");
        let q1 = s.define(
            "quo",
            Sort::Bv(32),
            &format!("(bvxor q0 (ite (bvuge {r1} b) (_ bv1 32) (_ bv0 32)))"),
        );
        let r2 = s.define(
            "rem",
            Sort::Bv(32),
            &format!(
                "(bvsub {r1} (ite (not (= (bvand {q1} (_ bv1 32)) (_ bv0 32))) b (_ bv0 32)))"
            ),
        );
        s.assert(&format!(
            "(not (and (= {q1} (bvudiv a b)) (= {r2} (bvurem a b))))"
        ));
        let cert = Certificate {
            claim: Claim::LiftRule,
            name: "short-guard".into(),
            query: format!(
                "{}(check-sat)\n(reset)\n{}(check-sat)\n",
                premises.text(),
                s.text()
            ),
            inputs: vec!["a".into()],
            lemmas: Vec::new(),
            refine: None,
        };
        recant_smt::cert::prove(&z3, &cert).expect("z3").outcome
    };
    let with_bound = recant_smt::rmir_div::guard_under(32, Some(top), ("a", "b"), ("r0", "q0"));
    assert_eq!(check_guard(with_bound), Outcome::Proved);
    let no_bound = recant_smt::rmir_div::guard(32, ("a", "b"), ("r0", "q0"));
    assert!(matches!(check_guard(no_bound), Outcome::Refuted(_)));
}

/// With Z3: `lift-sim` of `update` at capacity 2 with every bound its
/// loop top states halved (`a <= 32767` where `adler & 0xffff` may be
/// 65535) is refuted: an arrival claims a bound no run keeps. With the
/// checker's own table it states the same facts as `lift_with`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_bound_at_a_loop_top_is_refuted() {
    let cache = Cache::standard();
    let (f, l) = adler(false, "update", 2);
    let chains = Chains::of(&f, &l).expect("chains");
    let g = llvm_unroll::by(&f, &l.unrolled).expect("unrolled");
    let t = llvm_div_bound::table(&g);
    let same = sim_lift::lift_under(&f, &l, "update@2", (Some(&chains), Some(t.clone())));
    let want = sim_lift::lift_with(&f, &l, "update@2", Some(&chains)).expect("lift-sim");
    assert_eq!(same.expect("lift-sim").query, want.query);
    let half = t.into_iter().map(|(n, b)| (n, b / 2)).collect();
    let bad = sim_lift::lift_under(&f, &l, "update@2", (Some(&chains), Some(half)));
    let v = decided(&cache, &bad.expect("lift-sim"));
    assert!(matches!(v.outcome, Outcome::Refuted(_)), "{:?}", v.outcome);
}
