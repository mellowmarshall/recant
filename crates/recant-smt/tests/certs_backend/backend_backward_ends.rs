//! The backward form's own ends (#444): the word at `main`'s end, a
//! procedure's return `SWAPBR`, and the backward stops of the branch pair
//! path ends and spans that ran their words before.
//!
//! - **`main`'s `HALT`.** The inverse starts at `main`'s end and runs
//!   backward from the word before it, so before #444 the backward form
//!   never ran the word there: `main_halt: SWAPBR r31` in
//!   [`crate::backend_call_transfers::nested`] proved its words form, and
//!   only the forward forms refuted it. Now `main`'s first segment
//!   claims that the forward run from its start stops there with `THalt`
//!   (`sim_segment`'s `halts`).
//! - **A procedure's return `SWAPBR`.** A backward path enters a callee
//!   at its return `SWAPBR` only through the call's transfer undone (from
//!   `p + 1`, by the transfer lemma, which runs it, or by the encoding):
//!   the caller's segment runs that word. So a wrong one is refuted by the
//!   backward form alone.
//! - **The path ends' backward stops** (`backend_flow_back`): each
//!   branch pair's lemma, built and proved; near misses of it refuted.

use crate::backend_call_transfers::nested;
use crate::backend_memory_near::{changed, lines, outcome, refuted};
use crate::proof_helpers::prove_all;
use recant_backend::rules::flows::{FLOWS, Flow};
use recant_mir::wf;
use recant_smt::backend_flow::Placed;
use recant_smt::backend_flow_back::{BackStop, back_stops, lemma, lemma_with};
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_backend::{backend_backward, backend_backward_words, backend_words};

/// [`nested`] with the line `from` made `to`.
fn nested_with(from: &str, to: &str) -> (recant_mir::ir::Module, recant_backend::Compiled) {
    let (m, p) = nested();
    let near = changed(&p, &|a| lines(a, from, to));
    (m, near)
}

/// The backward form of [`nested`] with `main_halt: SWAPBR r31`: the form
/// with effects is refused by the structural check (which pins `main`'s
/// `HALT`), so the near miss is on the words form. Light: no solver,
/// about 0.1 s.
#[test]
fn a_wrong_halt_is_refused_by_the_structural_check() {
    let (m, near) = nested_with("main_halt: HALT", "main_halt: SWAPBR r31");
    let c = wf::check(&m).expect("checked");
    let e = backend_backward(&c, &near, "near: main_halt SWAPBR r31").expect_err("refused");
    assert!(e.to_string().contains("structural check"), "{e}");
}

/// `main_halt: SWAPBR r31` (#444's near miss): the forward run goes on
/// past `main`'s end (its link jumps into a callee from no call site), so
/// `backend-sim` of its words is refused when built; the backward words
/// form, which before #444 never ran that word and proved it, refutes it.
/// The real program's words form proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_halt_is_refuted_by_the_backward_form() {
    let (m, near) = nested_with("main_halt: HALT", "main_halt: SWAPBR r31");
    let c = wf::check(&m).expect("checked");
    let e = backend_words(&c, &near, "near: main_halt SWAPBR r31").expect_err("refused");
    assert!(e.to_string().contains("not a site"), "{e}");
    refuted(&backend_backward_words(&c, &near, "near: main_halt SWAPBR r31").expect("built"));
    let (m, p) = nested();
    let c = wf::check(&m).expect("checked");
    let real = backend_backward_words(&c, &p, "nested").expect("built");
    assert_eq!(outcome(&real), Outcome::Proved, "{}", real.name);
}

/// `q`'s return `SWAPBR r31` made `XORI r6, 0`: backward, `p`'s call is
/// undone from `p + 1`, which runs that word with the jump to it in
/// flight (BR not 0), so the run stops with `TCome` there, where the
/// inverse's call ends. The backward words form refutes it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_return_swapbr_is_refuted_by_the_backward_form() {
    let (m, near) = nested_with("p0_exit: SWAPBR r31", "p0_exit: XORI r6, 0");
    let c = wf::check(&m).expect("checked");
    refuted(&backend_backward_words(&c, &near, "near: p0_exit XORI r6, 0").expect("built"));
    let e = backend_backward(&c, &near, "near: p0_exit XORI r6, 0").expect_err("refused");
    assert!(e.to_string().contains("structural check"), "{e}");
}

/// The placed pairs that have a backward stop lemma, over every example,
/// memory program and [`nested`], each with whether its program has park
/// flags.
fn pairs() -> Vec<(Placed, bool)> {
    let (nm, np) = nested();
    let all =
        crate::backend_call_links::programs()
            .into_iter()
            .chain([("nested".to_string(), nm, np)]);
    let mut out = Vec::new();
    for (name, m, p) in all {
        let c = wf::check(&m).expect("checked");
        let r = recant_smt::backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        for pl in r.flow_lemmas {
            if lemma(&pl, p.uses_memory()).expect("built").is_some() {
                out.push((pl, p.uses_memory()));
            }
        }
    }
    out
}

fn back_lemmas() -> Vec<Certificate> {
    pairs()
        .iter()
        .map(|(pl, parked)| lemma(pl, *parked).expect("built").expect("a lemma"))
        .collect()
}

/// Each pair that starts a path at a `BNZ` has one, with and without park
/// flags, its name ending with ` back`, and each program's backward form
/// carries its pairs' (the hook stops by them). Light: about 1 s (builds
/// every program's structural check and backward form, no solver).
#[test]
fn every_flow_back_lemma_builds() {
    let each = pairs();
    assert!(each.iter().any(|(_, parked)| *parked));
    assert!(each.iter().any(|(_, parked)| !*parked));
    for (pl, parked) in &each {
        let x = lemma(pl, *parked).expect("built").expect("a lemma");
        assert!(x.name.ends_with(" back"), "{}", x.name);
        assert_eq!(x.name.contains(" parked "), *parked, "{}", x.name);
        assert_eq!(pl.inst.flow, "cond-jump", "{}", x.name);
    }
    let (nm, np) = nested();
    let all =
        crate::backend_call_links::programs()
            .into_iter()
            .chain([("nested".to_string(), nm, np)]);
    let mut carried = 0;
    for (name, m, p) in all {
        let c = wf::check(&m).expect("checked");
        let r = recant_smt::backend_struct::check(&c, &p).expect("checked");
        let cert = backend_backward(&c, &p, &name).expect("built");
        for pl in &r.flow_lemmas {
            if let Some(l) = lemma(pl, p.uses_memory()).expect("built") {
                assert!(
                    cert.lemmas.iter().any(|x| x.name == l.name),
                    "{name}: {}",
                    l.name
                );
                carried += 1;
            }
        }
    }
    assert_eq!(carried, each.len());
}

/// Every backward stop lemma of a pair proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_flow_back_lemma_proves() {
    let certs = back_lemmas();
    let n = prove_all("flow back lemma", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// A memory program's `cond-jump` and its two stops.
fn cond_jump() -> (Placed, &'static Flow, Vec<BackStop>) {
    let (pl, _) = pairs()
        .into_iter()
        .find(|(pl, parked)| *parked && pl.inst.flow == "cond-jump")
        .expect("a cond-jump in a memory program");
    let f = FLOWS
        .iter()
        .find(|f| f.name == "cond-jump")
        .expect("in the table");
    let stops = back_stops(f, &pl).expect("stops");
    assert_eq!(stops.len(), 2);
    (pl, f, stops)
}

/// Near misses of a `cond-jump`'s backward stop lemma (with park flags),
/// each refuted while the real one proves:
/// - without `c` live: a parked `c` stops with `TPark` at the `BNZ`;
/// - the BR of each stop swapped with the other's: the stop is at the
///   `BNZ`, with the other BR;
/// - its `BNZ` made `BGTZ` (the code changed, the stops kept): backward,
///   a negative `c` at the fall-through's end passes the branch as the
///   path, and does not stop.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_flow_back_lemma_is_refuted() {
    let (pl, f, stops) = cond_jump();
    let real = lemma_with(f, &pl, &stops, (true, true))
        .expect("built")
        .expect("a lemma");
    assert_eq!(outcome(&real), Outcome::Proved, "{}", real.name);
    let open = lemma_with(f, &pl, &stops, (true, false))
        .expect("built")
        .expect("a lemma");
    refuted(&open);
    let swapped: Vec<BackStop> = stops
        .iter()
        .zip(stops.iter().rev())
        .map(|(a, b)| BackStop { br: b.br, ..*a })
        .collect();
    assert_ne!(swapped, stops);
    refuted(
        &lemma_with(f, &pl, &swapped, (true, true))
            .expect("built")
            .expect("a lemma"),
    );
    let gtz: &'static Flow = Box::leak(Box::new(Flow {
        pieces: &[&["{s}: BGTZ {c}, {t}"], &["{t}: CBRA {s}"]],
        ..*f
    }));
    refuted(
        &lemma_with(gtz, &pl, &stops, (true, true))
            .expect("built")
            .expect("a lemma"),
    );
}

/// Wrong code for the flag instances and the stops after a write, in the
/// style of #427's and #433's reviews (made with `restepped`): the form
/// with effects refuses each by the structural check or refutes it, and
/// the words form refutes each that is wrong (`WAKE; PARK; WAKE` runs as
/// one `WAKE` does, so its words form proves; the structural check
/// refuses its two flag instances).
/// - a `wake` that checks its own register first (#427's review);
/// - `park b; a += b + c` with b's check after a's write
///   (`XORI r3; ADD r1, r2; XORI r2; ADD r1, r3`), and `park c` with c's
///   (`XORI r2; ADD r1, r2; XORI r3; ADD r1, r3`): the backward stop at
///   that check comes after a write, so its machine has the moved a, as
///   the real run does, where the inverse stops with a as it was;
/// - a check after a burn (`BURN r1; BURN w; XORI r1, 0`);
/// - two flag instances in one span (`WAKE r2; PARK r2; WAKE r2`);
/// - an access whose address register is `d` (`a <=> m[b]` on r1, r1);
/// - a home register used as a temporary (`a <=> m[b]` with c's r3 as
///   the guard's temporary).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_flag_code_is_refused_or_refuted_backward() {
    use crate::backend_memory_sim_near::{inst, parsed, restepped};
    use recant_backend::rules::Inst;
    let x = |r: u32| Inst {
        k: 0,
        ..inst("xori", &[r])
    };
    let exch = |regs: &[u32]| Inst {
        k: 5,
        ..inst("exch-guarded", regs)
    };
    let exch_pow2 = |regs: &[u32]| Inst {
        k: 4,
        ..inst("exch-pow2-guarded", regs)
    };
    let (wakes, abc) = (
        "a b\nprocedure main\n  park b;\n  wake b;\n  wake b",
        "a b c\nprocedure main\n  park b;\n  a += b + c",
    );
    let pc = "a b c\nprocedure main\n  park c;\n  a += b + c";
    let cases: Vec<(&str, u32, usize, Vec<Inst>, bool)> = vec![
        (wakes, 0, 2, vec![x(2), inst("wake", &[2])], true),
        (
            abc,
            0,
            1,
            vec![x(3), inst("add", &[1, 2]), x(2), inst("add", &[1, 3])],
            true,
        ),
        (
            pc,
            0,
            1,
            vec![x(2), inst("add", &[1, 2]), x(3), inst("add", &[1, 3])],
            true,
        ),
        (
            "a b\nprocedure main\n  burn a",
            0,
            0,
            vec![inst("burn", &[1, 4]), x(1)],
            true,
        ),
        (
            wakes,
            0,
            1,
            vec![inst("wake", &[2]), inst("park", &[2]), inst("wake", &[2])],
            false,
        ),
        (
            "a b\nprocedure main\n  a <=> m[b]",
            5,
            0,
            vec![exch(&[1, 1, 4, 5])],
            true,
        ),
        (
            "a b c\nprocedure main\n  a <=> m[b]",
            5,
            0,
            vec![exch(&[1, 2, 3, 5])],
            true,
        ),
        (
            "a b\nprocedure main\n  a <=> m[b]",
            4,
            0,
            vec![exch_pow2(&[1, 1, 4, 5])],
            true,
        ),
        (
            "a b c\nprocedure main\n  a <=> m[b]",
            4,
            0,
            vec![exch_pow2(&[1, 2, 3, 5])],
            true,
        ),
    ];
    for (src, msize, j, insts, wrong) in cases {
        let m = parsed(src);
        let c = wf::check(&m).expect("checked");
        let p = recant_backend::compile_mem(&c, msize).expect("compiles");
        assert_eq!(
            outcome(&backend_backward(&c, &p, src).expect("built")),
            Outcome::Proved
        );
        let near = restepped(&p, j, insts);
        match backend_backward(&c, &near, src) {
            Err(e) => assert!(e.to_string().contains("structural check"), "{src}: {e}"),
            Ok(cert) => refuted(&cert),
        }
        let words = backend_backward_words(&c, &near, src).expect("built");
        match wrong {
            true => refuted(&words),
            false => assert_eq!(outcome(&words), Outcome::Proved, "{src}"),
        }
    }
}

/// The pairs of `p` (compiled from `m`) of template `name` that have a
/// backward stop lemma, with the lemma's park flags.
fn of_kind(m: &recant_mir::ir::Module, p: &recant_backend::Compiled, name: &str) -> Vec<Placed> {
    let c = wf::check(m).expect("checked");
    let r = recant_smt::backend_struct::check(&c, p).expect("checked");
    r.flow_lemmas
        .into_iter()
        .filter(|pl| pl.inst.flow == name)
        .filter(|pl| lemma(pl, p.uses_memory()).expect("built").is_some())
        .collect()
}

/// One backward stop lemma of each kind, proved by name (#444's review):
/// a memory program's `cond-jump`; the far jump of
/// `backend_far_sim::long_then(300)` (`far-jump`) with `msize` 0 (words
/// alone) and 1 (park flags); and the real far jump of
/// `long_calls::real_far` (`far-jump-or`, the `chacha_quarter_round.rc`
/// rounds). Each proves, and two near misses of each are refuted: its two
/// stops' BRs swapped, and each stop one word past its `BNZ`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_back_lemma_of_each_kind_proves_and_its_near_misses_are_refuted() {
    let (pl, _, _) = cond_jump();
    let mut all: Vec<(Placed, bool)> = vec![(pl, true)];
    let m = crate::backend_far_sim::long_then(300);
    let c = wf::check(&m).expect("checked");
    for msize in [0, 1] {
        let p = crate::backend_far_sim::far(&c, msize, "main_s1", "main_n1");
        let ps = of_kind(&m, &p, "far-jump");
        assert_eq!(ps.len(), 1, "msize {msize}");
        all.extend(ps.into_iter().map(|pl| (pl, p.uses_memory())));
    }
    let (m, p) = crate::long_calls::real_far();
    let ps = of_kind(&m, &p, "far-jump-or");
    assert_eq!(ps.len(), 1);
    all.extend(ps.into_iter().map(|pl| (pl, p.uses_memory())));
    let mut real = Vec::new();
    for (pl, parked) in &all {
        let f = FLOWS
            .iter()
            .find(|f| f.name == pl.inst.flow)
            .expect("in the table");
        let stops = back_stops(f, pl).expect("stops");
        assert_eq!(stops.len(), 2, "{}", pl.inst.flow);
        assert!(stops.iter().any(|b| b.br != 0), "{}", pl.inst.flow);
        let built = |s: &[BackStop]| {
            lemma_with(f, pl, s, (*parked, true))
                .expect("built")
                .expect("a lemma")
        };
        real.push(built(&stops));
        let swapped: Vec<BackStop> = stops
            .iter()
            .zip(stops.iter().rev())
            .map(|(a, b)| BackStop { br: b.br, ..*a })
            .collect();
        refuted(&built(&swapped));
        let off: Vec<BackStop> = stops
            .iter()
            .map(|b| BackStop {
                start: b.start + 1,
                ..*b
            })
            .collect();
        refuted(&built(&off));
    }
    let kinds: Vec<String> = real.iter().map(|c| c.name.clone()).collect();
    for k in ["flow cond-jump ", "flow far-jump ", "flow far-jump-or "] {
        assert!(kinds.iter().any(|n| n.starts_with(k)), "{k}: {kinds:?}");
    }
    assert!(
        kinds
            .iter()
            .any(|n| n.starts_with("flow far-jump ") && n.ends_with(" parked back"))
    );
    assert!(
        kinds
            .iter()
            .any(|n| n.starts_with("flow far-jump ") && !n.contains(" parked "))
    );
    let n = prove_all("flow back lemma of each kind", &real, &|_, _| String::new());
    assert_eq!(n, 4);
}
