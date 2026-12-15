//! The `lift-sim` certificates (crate README, Simulation certificates) on
//! every lifted function of the fixture, its loops included: the lifted
//! program against the LLVM function, with the relation the lifter states
//! at each loop's top (`Lifted::headers`). Each is built twice with the
//! same text (no solver); the proofs of every one are the audit run's
//! cross-check of the structural lift check (#180, tests/backend_audit).
//! Near
//! misses: a wrong stated relation (two state words swapped, an ancilla
//! not yet computed said to hold a value, an arm's word said to be 0, a
//! branch fact flipped) is
//! refuted, and a program whose links move `out`'s word, or one that is
//! not well-formed R-MIR, is refused. Needs Z3 for
//! the proofs (scripts/smt/setup.sh).

use crate::support::{LIFTED_FUNCTIONS, LIFTED_LOOPS, demangled, ir, lifted, words, z3};
use recant_lift::Lifted;
use recant_lift::relation::Holds;
use recant_lift_kernels as k;
use recant_mir::interp::run;
use recant_mir::ir::{BinOp, Dir, Expr, Instr, Link, UpdateOp, Values};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_cache_entry;
use recant_smt::cert_split;
use recant_smt::llvm_ir;
use recant_smt::sim_lift;
use recant_smt::solver::ATTEMPT_RLIMIT;
use std::sync::Arc;

/// The iteration budget of an interpreter run here: enough for the loop
/// counts of [`confirm`]'s starts.
const BUDGET: u32 = 1 << 12;

/// The loop kernels, which [`native`] runs.
const LOOP_KERNELS: [&str; LIFTED_LOOPS] = [
    "kernels::qr_rounds_a",
    "kernels::ops_loop",
    "kernels::ops_loops",
    "kernels::ops_join_loop",
];

/// The native result of the loop kernel `path` on `a`.
fn native(path: &str, a: &[u32]) -> Option<u32> {
    match path {
        "kernels::qr_rounds_a" => Some(k::qr_rounds_a(a[0], a[1], a[2], a[3], a[4])),
        "kernels::ops_loop" => Some(k::ops_loop(a[0], a[1], a[2])),
        "kernels::ops_loops" => Some(k::ops_loops(a[0], a[1], a[2])),
        "kernels::ops_join_loop" => Some(k::ops_join_loop(a[0], a[1], a[2])),
        _ => None,
    }
}

/// The `lift-sim` certificate of every lifted function, and how many of
/// them hold a loop.
fn certificates_of(items: &[(String, recant_lift::Lifted)]) -> (Vec<Certificate>, usize) {
    let smt_gated = llvm_ir::gate(ir::ir_host()).expect("gate");
    let (mut certs, mut looped) = (Vec::new(), 0);
    for (sym, l) in items {
        let f = llvm_ir::read_gated(&smt_gated, sym).expect("read");
        let name = format!("lifted {}", demangled(sym));
        looped += usize::from(!l.headers.is_empty());
        certs.push(sim_lift::lift(&f, l, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
    }
    (certs, looped)
}

fn check_parts(x: &Certificate) {
    // one query per claim (#196): each the premises' check and its
    // claim's, the claims in order
    let parts = cert_split::split(x).expect("one check per claim");
    let checks = x.query.matches("(check-sat)").count();
    assert_eq!(parts.len() + 1, checks, "{}", x.name);
    for i in 0..parts.len() {
        let p = parts.part(i);
        assert_eq!(p.query.matches("(check-sat)").count(), 2, "{}", x.name);
        assert!(!p.query.contains("(push)"), "{}", x.name);
    }
}

fn check_same(x: &Certificate, y: &Certificate) {
    assert_eq!(x.name, y.name);
    assert_eq!(x.query, y.query, "{}", x.name);
    assert_eq!(x.lemmas.len(), y.lemmas.len(), "{}", x.name);
    for (lx, ly) in x.lemmas.iter().zip(&y.lemmas) {
        check_same(lx, ly);
    }
}

fn check_lift_sim_queries(items: &[(String, Lifted)]) -> usize {
    let (a, looped) = certificates_of(items);
    let (b, _) = certificates_of(items);
    for (x, y) in a.iter().zip(&b) {
        check_same(x, y);
        if x.lemmas.is_empty() {
            check_parts(x);
        } else {
            assert!(
                cert_split::split(x).is_none(),
                "{}: split must refuse certificates carrying lemmas",
                x.name
            );
            let bare = Certificate {
                lemmas: Vec::new(),
                ..x.clone()
            };
            check_parts(&bare);
        }
    }
    looped
}

#[test]
#[ignore = "tier2"]
fn tier2_lift_simulation_queries_are_built_and_the_same_on_every_build() {
    let _budget = recant_meter_budgets::budget!();
    let all = lifted();
    assert_eq!(all.len(), LIFTED_FUNCTIONS, "lift-sim");
    let looped = check_lift_sim_queries(&all);
    assert_eq!(looped, LIFTED_LOOPS, "lifted loops");
}

/// Tier 1 representative: first, last, and every 10th lifted function's `lift-sim` queries.
#[test]
fn lift_simulation_queries_sample_builds_and_repeats() {
    let ir_text = ir::ir_host();
    let lift_gated = recant_lift::gate(ir_text).expect("gate");
    let syms = llvm_ir::defines(ir_text);
    let last = syms.len().saturating_sub(1);
    let items: Vec<(String, Lifted)> = syms
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i == last || *i % 10 == 0)
        .filter_map(|(_, sym)| {
            recant_lift::lift_gated(&lift_gated, &sym)
                .ok()
                .map(|l| (sym, l))
        })
        .filter(|(_, l)| l.memory.is_none())
        .collect();
    assert!(!items.is_empty());
    check_lift_sim_queries(&items);
}

/// A part is formed when it is asked for (#552), and its text is byte for
/// byte the merged query with every other claim's `(push)` .. `(pop)`
/// taken out, and its own `(push)` and `(pop)`: the premises, its claim
/// negated, `(check-sat)`. So its cache key is that text's. On the real
/// `lift-sim` certificate of `ops_loops`, from the committed RV32IM IR (no
/// solver, no compile).
#[test]
fn a_part_is_the_merged_query_with_its_claim_alone() {
    let ir_text = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
    let sym = llvm_ir::defines(ir_text)
        .into_iter()
        .find(|s| demangled(s) == "kernels::ops_loops")
        .expect("ops_loops");
    let l = recant_lift::lift(ir_text, &sym).expect("lifted");
    let f = llvm_ir::read(ir_text, &sym).expect("read");
    let cert = sim_lift::lift(&f, &l, "ops_loops").expect("built");
    let parts = cert_split::split(&cert).expect("one check per claim");
    // the claims' blocks, read apart from `cert_split`
    let reset = cert.query.find("(reset)\n").expect("a reset");
    let at = reset + cert.query[reset..].find("(push)\n").expect("a claim");
    let blocks: Vec<&str> = cert.query[at..].split_inclusive("(pop)\n").collect();
    assert!(blocks.len() >= 2, "{} claims", blocks.len());
    assert_eq!(parts.len(), blocks.len());
    let cache = Cache::at(
        &std::env::temp_dir().join("recant-552-never-made"),
        &recant_smt::solver::pin(),
    );
    for (i, b) in blocks.iter().enumerate() {
        let alone = b
            .strip_prefix("(push)\n")
            .and_then(|b| b.strip_suffix("(pop)\n"));
        let plain = format!("{}{}", &cert.query[..at], alone.expect("one block"));
        let part = parts.part(i);
        assert_eq!(part.query, plain, "part {i}");
        let key = |q: &str| cache.key(q, ATTEMPT_RLIMIT);
        assert_eq!(key(&part.query), key(&plain), "part {i}");
        assert_eq!(
            (part.name, part.inputs),
            (format!("{} claim {i}", cert.name), cert.inputs.clone())
        );
        assert!(part.lemmas.is_empty() && part.refine.is_none());
    }
}

/// The lifted function `path` and its LLVM function.
fn function(path: &str) -> (Lifted, llvm_ir::Func) {
    let (sym, l) = lifted()
        .into_iter()
        .find(|(s, _)| demangled(s) == path)
        .expect(path);
    (l, llvm_ir::read(ir::ir_host(), &sym).expect("read"))
}

/// `l`'s certificate with its relation changed by `wrong` is refuted.
fn refuted(l: &Lifted, f: &llvm_ir::Func, what: &str, wrong: &dyn Fn(&mut Lifted)) {
    let mut bad = l.clone();
    wrong(&mut bad);
    assert_ne!(bad.headers, l.headers, "{what}: the relation changed");
    let cert = sim_lift::lift(f, &bad, what).expect("built");
    // one check each, at once (#196)
    match same_as_merged(what, &cert) {
        Outcome::Refuted(cex) => println!("near miss refuted: {what}: {} inputs", cex.len()),
        other => panic!("{what}: a wrong relation is not refuted: {other:?}"),
    }
}

/// The outcome of `cert` one check each ([`cert_split::prove`]), checked
/// against the merged query's, exact first (the abstract form of
/// `ops_loops` costs minutes, #196): the same kind, and for a refutation
/// the same first refuted claim and the same counterexample inputs.
fn same_as_merged(what: &str, cert: &Certificate) -> Outcome {
    let (z, cache) = (z3(), Cache::standard());
    let split = cert_split::prove(&z, cert).expect("decided");
    let merged =
        cert::prove_first(&z, &cache, cert, ATTEMPT_RLIMIT, cert::First::Exact).expect("decided");
    let names = |o: &Outcome| match o {
        Outcome::Refuted(c) => Some(c.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()),
        _ => None,
    };
    assert_eq!(names(&split.outcome), names(&merged.outcome), "{what}");
    if matches!(split.outcome, Outcome::Refuted(_)) {
        // the first refuted claim: the split part's index, and the merged
        // query's first `sat` after its premises
        let parts = cert_split::split(cert).expect("split");
        let at = (0..parts.len()).position(|i| parts.part(i).query == split.query);
        let kept = cache.lookup(&cert.query, ATTEMPT_RLIMIT).expect("kept");
        let answers = cert_cache_entry::statuses(&kept).expect("answers");
        let first = answers.iter().skip(1).position(|a| a == "sat");
        assert_eq!(at, first, "{what}: the first refuted claim");
    }
    split.outcome
}

/// Wrong relations at real loop tops are refuted: two state words of
/// `ops_loop` swapped, an ancilla of `qr_rounds_a` that the loop's top has
/// not computed yet said to hold a value, a word of `ops_join_loop` that
/// depends on the arm of the branch before the loop said to be 0, a branch
/// fact of `ops_loops` flipped.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_lift_relations_are_refuted() {
    type Wrong = (
        &'static str,
        &'static str,
        &'static (dyn Fn(&mut Lifted) + Sync),
    );
    let cases: [Wrong; 4] = [
        ("kernels::ops_loop", "ops_loop, two phis swapped", &|b| {
            let h = &mut b.headers[0];
            let at: Vec<usize> = (0..h.holds.len())
                .filter(|i| matches!(&h.holds[*i], Holds::Value(n) if n.contains("sroa")))
                .collect();
            h.holds.swap(at[0], at[1]);
        }),
        (
            "kernels::qr_rounds_a",
            "qr_rounds_a, an ancilla not yet computed said to hold a value",
            &|b| {
                let h = &mut b.headers[0];
                let vars = &b.module.vars;
                let at = (0..h.holds.len())
                    .rfind(|i| h.holds[*i] == Holds::Zero && vars[*i].contains("lcmp"))
                    .expect("the epilogue's condition, computed after the loop");
                h.holds[at] = Holds::Value("xtraiter".to_string());
            },
        ),
        (
            "kernels::ops_join_loop",
            "ops_join_loop, an arm's word said to be 0",
            &|b| {
                let h = &mut b.headers[0];
                let at = h
                    .holds
                    .iter()
                    .position(|x| *x == Holds::Any)
                    .expect("a word that depends on the arm");
                h.holds[at] = Holds::Zero;
            },
        ),
        (
            "kernels::ops_loops",
            "ops_loops, a branch fact flipped",
            &|b| {
                let h = &mut b.headers[0];
                let last = h.facts.len() - 1;
                h.facts[last].1 = !h.facts[last].1;
            },
        ),
    ];
    // the cases at once (#194)
    recant_smt::cert_par::each(&cases, |(path, what, wrong)| {
        let (l, f) = function(path);
        refuted(&l, &f, what, *wrong);
    });
}

/// Swap places `i` and `j` of the words `link` passes.
fn swap_words(link: &mut Link, i: usize, j: usize) {
    match link {
        Link::Ends(v) | Link::Jump(_, v) => v.edit(|l| l.swap(i, j)),
        Link::Fork(f) => f.values.edit(|l| l.swap(i, j)),
    }
}

/// A lifted program whose links move `out`'s word into an ancilla, with
/// no instruction (review mutant M-P): the `begin` block's tail and the
/// `end` block's tail pass `out` and an ancilla that every loop top states
/// as 0 in each other's places. Each loop kernel's is refused (the cut
/// checks that a tail passes each variable's word in its own place), and
/// the interpreter shows it wrong: the result ends in the ancilla, `out`
/// is 0.
fn check_link_moves_out(paths: &[&str], expected_zero_ancilla: usize) {
    let mut verified_zero_ancilla = 0;
    for path in paths {
        let (l, f) = function(path);
        let o = l.out();
        let zero_ancilla = ((o + 1)..l.module.vars.len())
            .find(|a| l.headers.iter().all(|h| h.holds[*a] == Holds::Zero));
        let a = zero_ancilla.unwrap_or(o + 1);
        assert!(a < l.module.vars.len(), "{path}: at least one ancilla");
        let mut bad = l.clone();
        let main = &mut bad.module.main;
        let ends = |head: bool| {
            main.blocks
                .iter()
                .position(|b| matches!(if head { &b.head } else { &b.tail }, Link::Ends(_)))
                .expect("begin and end")
        };
        let (begin, end) = (ends(true), ends(false));
        swap_words(&mut Arc::make_mut(&mut main.blocks[begin]).tail, o, a);
        swap_words(&mut Arc::make_mut(&mut main.blocks[end]).tail, o, a);
        let e = sim_lift::lift(&f, &bad, path).expect_err("the moved word is refused");
        assert!(e.to_string().contains("in its own place"), "{path}: {e}");
        if zero_ancilla.is_some() {
            let n = l.inputs.len();
            let ch = bad.checked().expect("still well-formed R-MIR");
            let mut start = l.store(&words(n, 9));
            start[n - 1] &= 0x1f;
            let end = run(&ch, Dir::Forward, recant_lift::FUEL, BUDGET, &start).expect("runs");
            let want = native(path, &start[..n]).expect("a loop kernel");
            println!(
                "refused: {path}, out moved to {}: {e}; the interpreter ends with out {:x}, the ancilla {:x}, native {want:x}",
                l.module.vars[a], end[o], end[a]
            );
            assert_eq!((end[o], end[a]), (0, want), "{path}");
            verified_zero_ancilla += 1;
        }
    }
    assert_eq!(
        verified_zero_ancilla, expected_zero_ancilla,
        "exact loop-kernel count checking the moved-word interpreter run"
    );
}

#[test]
#[ignore = "tier2"]
fn tier2_a_link_that_moves_out_is_refused() {
    let _budget = recant_meter_budgets::budget!();
    check_link_moves_out(&LOOP_KERNELS, 2);
}

/// Tier 1 representative: first loop kernel (`kernels::qr_rounds_a`).
#[test]
fn a_link_that_moves_out_sample_is_refused() {
    check_link_moves_out(&LOOP_KERNELS[..1], 1);
}

/// A lifted module that R-MIR's checks refuse is refused (re-review
/// mutant W1): the first update of each loop kernel's `begin` block reads
/// its own source (`x ^= e ^ (x & 0)`, the same word), so the interpreter
/// cannot run it, and the claim, which excludes `SAssert` only, would rest
/// on core law L3 for a module it does not hold for.
fn check_not_well_formed(paths: &[&str]) {
    for path in paths {
        let (l, f) = function(path);
        let mut bad = l.clone();
        let main = &mut bad.module.main;
        let begin = main
            .blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)))
            .expect("a begin block");
        let Some(Instr::Update { src, e, .. }) =
            Arc::make_mut(&mut main.blocks[begin]).body.first_mut()
        else {
            panic!("{path}: the begin block starts with an update");
        };
        let zero = Expr::Bin(
            BinOp::And,
            Box::new(Expr::Val(*src)),
            Box::new(Expr::Lit(0)),
        );
        *e = Expr::Bin(BinOp::Xor, Box::new(e.clone()), Box::new(zero));
        assert!(bad.checked().is_err(), "{path}: R-MIR's checks refuse it");
        let err = sim_lift::lift(&f, &bad, path).expect_err("refused");
        println!("refused: {path}, an update that reads its own source: {err}");
        assert!(err.to_string().contains("not well-formed"), "{path}: {err}");
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_a_module_that_is_not_well_formed_is_refused() {
    let _budget = recant_meter_budgets::budget!();
    check_not_well_formed(&LOOP_KERNELS);
}

/// Tier 1 representative: first loop kernel (`kernels::qr_rounds_a`).
#[test]
fn a_module_that_is_not_well_formed_sample_is_refused() {
    check_not_well_formed(&LOOP_KERNELS[..1]);
}

/// `l` with every loop's counter step `k += 1` (and its inverse in the
/// uncompute half, `k -= 1`) given the operator `op` and the literal `by`.
fn counter_steps(l: &Lifted, op: UpdateOp, by: u32) -> Lifted {
    let mut bad = l.clone();
    let counters: Vec<usize> = l.headers.iter().map(|h| h.counter).collect();
    let is_k = |e: &Expr, vals: &Values| {
        matches!(e, Expr::Bin(BinOp::Eq, x, z)
            if **z == Expr::Lit(0) && counters.iter().any(|c| **x == Expr::Val(vals.at(*c))))
    };
    for b in bad.module.main.blocks.iter_mut().map(Arc::make_mut) {
        let top = matches!(&b.head, Link::Fork(f) if is_k(&f.cond, &f.values));
        let bottom = matches!(&b.tail, Link::Fork(f) if is_k(&f.cond, &f.values));
        let (head, tail) = (b.head.values().to_vec(), b.tail.values().to_vec());
        for i in &mut b.body {
            if let Instr::Update { op: o, dst, src, e } = i
                && *e == Expr::Lit(1)
                && ((top && head.contains(src)) || (bottom && tail.contains(dst)))
            {
                *o = op;
                *e = Expr::Lit(by);
            }
        }
    }
    assert_ne!(bad.module, l.module, "the counter steps changed");
    bad
}

/// A lifted loop whose counter does not step by 1 is refuted, with its
/// relation as the lifter states it (review mutants M4, `k += 0`, and M1b,
/// `k ^= 0xffff_ffff`); with M4's relation, the counter stated as `Any`,
/// it is refused. The interpreter shows each wrong: it stops with
/// `SAssert` at a loop's top, or runs out of budget in the uncompute half.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_counter_that_does_not_step_by_one_is_refuted() {
    // the kernels at once (#194)
    recant_smt::cert_par::each(&LOOP_KERNELS, |path| {
        let path = *path;
        let (l, f) = function(path);
        for (what, op, by) in [
            ("k += 0", UpdateOp::Add, 0),
            ("k ^= 0xffffffff", UpdateOp::Xor, 0xffff_ffff),
        ] {
            let bad = counter_steps(&l, op, by);
            let cert = sim_lift::lift(&f, &bad, path).expect("built");
            // one check each, at once (#196)
            let Outcome::Refuted(cex) = same_as_merged(&format!("{path}, {what}"), &cert) else {
                panic!("{path}, {what}: not refuted");
            };
            let ch = bad.checked().expect("checked");
            let n = l.inputs.len();
            // the first start where the run does not end with the native
            // result in out and every ancilla 0
            let wrong = words(400 * n, 41).chunks_exact(n).find_map(|a| {
                let mut a = a.to_vec();
                a[n - 1] = 40;
                let start = l.store(&a);
                let got = run(&ch, Dir::Forward, recant_lift::FUEL, BUDGET, &start);
                let mut want = start.clone();
                want[l.out()] = native(path, &start[..n]).unwrap_or(0);
                (got.as_ref() != Ok(&want)).then(|| format!("from {a:x?}: {got:x?}"))
            });
            println!(
                "refuted: {path}, {what}: {} inputs; the interpreter: {wrong:?}",
                cex.len()
            );
            assert!(
                wrong.is_some(),
                "{path}, {what}: the interpreter shows it wrong"
            );
        }
        let mut any = counter_steps(&l, UpdateOp::Add, 0);
        for h in &mut any.headers {
            h.holds[h.counter] = Holds::Any;
        }
        let e = sim_lift::lift(&f, &any, path).expect_err("refused");
        println!("refused: {path}, k += 0 and the counter stated Any: {e}");
    });
}
