//! The threaded pairs (#791, `backend_flow_pair`): in a memory module, a
//! conditional jump into a conditional entry through an empty block is
//! one `BNZ c` / `CBNZ d` pair, and the block has no code. A loop's back
//! edge (`c` and `d` two registers) and an empty `if` arm (`c` is `d`)
//! run as the emulator says forward and backward, pass the structural
//! check, run no word of a pair in any simulation form, and prove their
//! pair lemma and certificates with Z3. Near misses are refused or
//! refuted: the registers swapped, the offset wrong, a block with code
//! threaded, and a pair in a words-only module.

use crate::backend_memory_near::{changed, refuted};
use crate::proofs::prove_all;
use recant_backend::exec::Outcome;
use recant_backend::{Compiled, FlowStep, Target, compile_mem};
use recant_emu::machine::Dir;
use recant_mir::ir::{Link, Module};
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_smt::backend_flow::Placed;
use recant_smt::backend_flow_pair::{Out, Runs, runs, threaded};
use recant_smt::backend_flow_pair_lemma::{lemma, lemma_with};
use recant_smt::backend_struct::check;
use recant_smt::sim_backend::{backward_fallbacks, fallbacks};

/// A loop whose back edge is threaded: it exits on `rem == 0` (its
/// return part deferred, #784) and enters on `i == 0`.
const LOOP: &str = "i rem z\nprocedure main\n  rem += 3;\n  from i == 0 do rem -= 1; i += 1 loop skip until rem == 0\n";

/// An `if` whose deferred `then` arm is empty: `c` is `d`.
const ARM: &str = "x y z\nprocedure main\n  if x then skip else y += 1 fi x\n";

/// The program memory that makes each a memory module (`Layout::stops`).
const MSIZE: u32 = 4;

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

/// The programs with a threaded pair: name, module, compiled.
fn programs() -> Vec<(&'static str, Module, Compiled)> {
    [("back edge", LOOP), ("empty arm", ARM)]
        .into_iter()
        .map(|(name, src)| {
            let m = module(src);
            let c = wf::check(&m).expect("checked");
            let p = compile_mem(&c, MSIZE).expect("compiles");
            assert!(p.uses_memory(), "{name}: a memory module");
            (name, m, p)
        })
        .collect()
}

/// The placed pair of `p` and its canonical placement.
fn pair(m: &Module, p: &Compiled) -> (Placed, Placed) {
    let c = wf::check(m).expect("checked");
    let r = check(&c, p).expect("the structural check passes");
    let real = r.flow_placed.iter().find(|x| x.inst.flow == "cond-pair");
    let canon = r.flow_lemmas.iter().find(|x| x.inst.flow == "cond-pair");
    (
        real.expect("a threaded pair").clone(),
        canon.expect("its lemma").clone(),
    )
}

/// The threaded block of `main` of `p` (its index).
fn block(m: &Module, p: &Compiled) -> usize {
    let th = threaded(p, Target::Main, &m.main).expect("threaded");
    assert_eq!(th.len(), 1, "one threaded block");
    *th.keys().next().expect("one")
}

/// Each runs as the emulator says, forward then backward to its start:
/// the loop's `i` counts its 3 passes (`rem` from 3 to 0), and a loop
/// entered with `i` not 0 stops with `TCome` at its entry; the `if` adds
/// 1 to `y` only where `x` is 0.
#[test]
fn threaded_pairs_run_forward_and_backward() {
    let all = programs();
    let cases: [(usize, [u32; 3], Option<[u32; 3]>); 5] = [
        (0, [0, 0, 0], Some([3, 0, 0])),
        (0, [2, 0, 0], None),
        (1, [0, 0, 0], Some([0, 1, 0])),
        (1, [1, 0, 0], Some([1, 0, 0])),
        (1, [7, 5, 0], Some([7, 5, 0])),
    ];
    for (k, store, want) in cases {
        let (name, _, p) = &all[k];
        let f = p.run(p.load(&store, Dir::Forward), 10_000);
        let Some(end) = want else {
            assert!(matches!(f, Outcome::Assert(_)), "{name} {store:?}: {f:?}");
            continue;
        };
        // the store, then the program's memory (0 here)
        let Outcome::Done(got) = f else {
            panic!("{name} {store:?}: {f:?}")
        };
        assert_eq!(got[..3], end, "{name} {store:?}");
        assert!(got[3..].iter().all(|w| *w == 0), "{name} {store:?}");
        let b = p.run(p.load(&got, Dir::Backward), 10_000);
        let Outcome::Done(back) = b else {
            panic!("{name} {store:?} backward: {b:?}")
        };
        assert_eq!(back[..3], store, "{name} {store:?} backward");
    }
}

/// The pair is `BNZ c` at the jump and `CBNZ d` at the entry, the block
/// between them has no code (no body label), it is a `cond-pair` on two
/// registers for the loop and on one for the `if`; the structural check
/// passes and no simulation form runs a word of a pair or a span.
/// Light: no solver.
#[test]
fn threaded_pairs_check_and_run_no_words() {
    for (name, m, p) in programs() {
        let k = block(&m, &p);
        assert!(
            !p.program.labels.contains_key(&Target::Main.body(k)),
            "{name}: block {k} has no code"
        );
        let (real, _) = pair(&m, &p);
        let [c, d] = real.inst.regs[..] else {
            panic!("{name}: two registers")
        };
        assert_eq!(c == d, name == "empty arm", "{name}: {c} {d}");
        assert!(p.asm.contains(&format!("BNZ {c}, {}", real.inst.labels[1])));
        assert!(
            p.asm
                .contains(&format!("CBNZ {d}, {}", real.inst.labels[0]))
        );
        let c = wf::check(&m).expect("checked");
        for back in [false, true] {
            let f = fallbacks(&c, &p, back).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((f.spans, f.paths), (0, 0), "{name} back {back}");
        }
        let b = backward_fallbacks(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let ran = [b.spans, b.paths, b.links, b.transfers, b.exchs];
        assert_eq!(ran, [0; 5], "{name} backward form");
    }
}

/// The runs of the loop's pair: five cases forward from `s`, three from
/// `t`, and backward from `t + 1`, `s + 1` and `(t, t - s)`; the `if`'s
/// (`c` is `d`) leave out every case that needs `c` and `d` apart: three
/// from `s`, and backward only from `t + 1` and `s + 1`. With `c` live
/// and `d` parked, the stop at `t` has `t - s` in BR.
#[test]
fn threaded_pair_runs_leave_out_clashing_cases() {
    let all = programs();
    let count = |r: &Runs| -> (Vec<usize>, Vec<usize>) {
        (
            r.fwd.iter().map(|x| x.1.len()).collect(),
            r.back.iter().map(|x| x.1.len()).collect(),
        )
    };
    let (real, _) = pair(&all[0].1, &all[0].2);
    let r = runs(&real).expect("runs");
    assert_eq!(count(&r), (vec![5, 3], vec![5, 3, 3]));
    let (s, t) = (real.at[0], real.at[1]);
    let off = t.wrapping_sub(s);
    let parked_at_t = r.fwd[0]
        .1
        .iter()
        .filter(|x| x.out == Out::Stop(recant_smt::pisa::Why::TPark, t, off));
    assert_eq!(parked_at_t.count(), 1, "TPark at t with t - s in flight");
    let (real, _) = pair(&all[1].1, &all[1].2);
    let r = runs(&real).expect("runs");
    assert_eq!(count(&r), (vec![3, 3], vec![3, 3]));
}

/// The loop's back edge exits on a word and enters on a word: it would be
/// a `cond-jump` and a `cond-entry` through an empty block in a words-only
/// module, where nothing is threaded; a pair placed there is refused, as
/// is a pair through a block with code. Light: no solver.
#[test]
fn a_pair_through_a_block_with_code_or_without_stops_is_refused() {
    let inject = |p: &Compiled, m: &Module, k: usize| -> Compiled {
        let b = &m.main.blocks[k];
        let (Link::Jump(l, _), Link::Jump(e, _)) = (&b.head, &b.tail) else {
            panic!("block {k}: jumps")
        };
        let t = Target::Main;
        let inst = recant_backend::rules::flows::FlowInst::of(
            "cond-pair",
            vec![p.layout.cond(), p.layout.cond()],
            vec![t.link('s', *l), t.link('t', *e)],
            0,
        );
        let mut q = p.clone();
        q.flows.push(FlowStep { target: t, inst });
        q
    };
    // words only: the same loop
    let m = module(LOOP);
    let c = wf::check(&m).expect("checked");
    let p = recant_backend::compile(&c).expect("compiles");
    assert!(!p.uses_memory());
    let k = jumps_block(&m);
    let e = check(&c, &inject(&p, &m, k)).err().unwrap_or_default();
    assert!(e.contains("in a module without stops"), "{e}");
    // with code: the back edge adds to `z`
    let busy = LOOP.replace("loop skip", "loop z += 1");
    let m = module(&busy);
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, MSIZE).expect("compiles");
    let k = (0..m.main.blocks.len())
        .find(|k| {
            let b = &m.main.blocks[*k];
            matches!((&b.head, &b.tail), (Link::Jump(..), Link::Jump(..))) && !b.body.is_empty()
        })
        .expect("the back edge");
    let e = check(&c, &inject(&p, &m, k)).err().unwrap_or_default();
    assert!(e.contains("through a block with code"), "{e}");
}

/// The empty block between two jumps of `m`'s `main`.
fn jumps_block(m: &Module) -> usize {
    (0..m.main.blocks.len())
        .find(|k| {
            let b = &m.main.blocks[*k];
            matches!((&b.head, &b.tail), (Link::Jump(..), Link::Jump(..))) && b.body.is_empty()
        })
        .expect("an empty block")
}

/// The pair's words with its registers swapped (`BNZ d`, `CBNZ c`), its
/// instance swapped to match, is refused: the forks' facts are on `c` and
/// `d`, in that order. The
/// `CBNZ`'s offset one word off is refused: the word is not the
/// instance's. Light: no solver.
#[test]
fn a_swapped_or_moved_pair_is_refused() {
    let all = programs();
    let (_, m, p) = &all[0];
    let c = wf::check(m).expect("checked");
    let (real, _) = pair(m, p);
    let (r0, r1) = (real.inst.regs[0], real.inst.regs[1]);
    let (s, t) = (&real.inst.labels[0], &real.inst.labels[1]);
    let swap = |a: &str| {
        a.replace(&format!("BNZ {r0}, {t}"), &format!("BNZ {r1}, {t}"))
            .replace(&format!("CBNZ {r1}, {s}"), &format!("CBNZ {r0}, {s}"))
    };
    let mut q = changed(p, &swap);
    for f in q.flows.iter_mut().filter(|f| f.inst.flow == "cond-pair") {
        f.inst.regs.reverse();
    }
    // the fall-in (or the jump) reads the other register
    let e = check(&c, &q).err().unwrap_or_default();
    assert!(e.contains("cond-pair") || e.contains("the pair at"), "{e}");
    let at = p.program.labels[t.as_str()];
    let moved = |a: &str| a.replace(&format!("BNZ {r0}, {t}"), &format!("BNZ {r0}, {}", at + 1));
    let q = changed(p, &moved);
    let e = check(&c, &q).err().unwrap_or_default();
    assert!(e.contains("is not the instance's"), "{e}");
}

/// Each pair lemma (two registers, and one) and every program's
/// simulation certificates prove: forward, backward and the backward
/// form, the pair's every case taken as its lemma says.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn threaded_pair_certificates_prove() {
    use recant_smt::sim_backend::{backend, backend_back, backend_backward};
    let mut certs = Vec::new();
    for (name, m, p) in programs() {
        let c = wf::check(&m).expect("checked");
        let (_, canon) = pair(&m, &p);
        certs.push(lemma(&canon).expect("built"));
        certs.push(backend(&c, &p, &format!("{name} sim")).expect("sim fwd"));
        certs.push(backend_back(&c, &p, &format!("{name} sim inv")).expect("sim inv"));
        certs.push(backend_backward(&c, &p, &format!("{name} sim bwd")).expect("sim bwd"));
    }
    let n = prove_all("threaded-pairs", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// The pair lemma's near misses are refuted: `c` and `d` swapped in its
/// cases, the stop at `t` with `s - t` in BR (the offset the wrong way)
/// and a landing one word on.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn threaded_pair_lemma_near_misses_are_refuted() {
    use recant_smt::backend_flow_pair::{Atom, Case};
    let all = programs();
    let (_, canon) = pair(&all[0].1, &all[0].2);
    let f = recant_backend::rules::flows::flow("cond-pair").expect("the table's");
    let real = runs(&canon).expect("runs");
    let (c, d) = (canon.inst.regs[0], canon.inst.regs[1]);
    let (s, t) = (canon.at[0], canon.at[1]);
    let map = |g: &dyn Fn(&Case) -> Case| Runs {
        fwd: real
            .fwd
            .iter()
            .map(|(k, v)| (*k, v.iter().map(g).collect()))
            .collect(),
        back: real
            .back
            .iter()
            .map(|(k, v)| (*k, v.iter().map(g).collect()))
            .collect(),
    };
    let swapped = map(&|x| Case {
        atoms: x
            .atoms
            .iter()
            .map(|a| match *a {
                Atom::Zero(r, z) => Atom::Zero(if r == c { d } else { c }, z),
                Atom::Live(r, l) => Atom::Live(if r == c { d } else { c }, l),
            })
            .collect(),
        out: x.out,
    });
    refuted(&lemma_with(f, &canon, &swapped).expect("built"));
    let back_br = map(&|x| Case {
        out: match x.out {
            Out::Stop(w, p, br) if p == t && br != 0 => Out::Stop(w, p, s.wrapping_sub(t)),
            o => o,
        },
        atoms: x.atoms.clone(),
    });
    refuted(&lemma_with(f, &canon, &back_br).expect("built"));
    let one_on = map(&|x| Case {
        out: match x.out {
            Out::Land(p) if p == t + 1 => Out::Land(p + 1),
            o => o,
        },
        atoms: x.atoms.clone(),
    });
    refuted(&lemma_with(f, &canon, &one_on).expect("built"));
}

/// `crc32::checksum` at cap 43 (`crate::crc32_rv32`), compiled with its
/// data memory: its loop's back edge is the threaded block.
fn crc32() -> (Module, Compiled) {
    let (_, l) = crate::crc32_rv32::both(crate::crc32_rv32::rv32_ir(), crate::crc32_rv32::CAP);
    let w = l.memory.as_ref().expect("wrapped data memory");
    let c = wf::check(&w.module).expect("checked");
    let p = compile_mem(&c, w.msize()).expect("compiles");
    (w.module.clone(), p)
}

/// The pairs of `p` (placed) and their canonical placements.
fn pairs(m: &Module, p: &Compiled) -> (Vec<Placed>, Vec<Placed>) {
    let c = wf::check(m).expect("checked");
    let r = check(&c, p).expect("the structural check passes");
    let of = |s: &std::collections::BTreeSet<Placed>| -> Vec<Placed> {
        s.iter()
            .filter(|x| x.inst.flow == "cond-pair")
            .cloned()
            .collect()
    };
    (of(&r.flow_placed), of(&r.flow_lemmas))
}

/// The scorecard's `crc32::checksum` has three threaded blocks: its
/// loop's back edge (`c` and `d` two registers) and two empty `if` arms
/// (`c` is `d`). It passes the structural check and runs no word of a
/// pair or a span in any simulation form. Light: no solver.
#[test]
fn crc32_threaded_pairs_check_and_run_no_words() {
    let (m, p) = crc32();
    let th = threaded(&p, Target::Main, &m.main).expect("threaded");
    assert_eq!(th.len(), 3, "{th:?}");
    let (real, canon) = pairs(&m, &p);
    let two = |x: &Placed| x.inst.regs[0] != x.inst.regs[1];
    assert_eq!(real.iter().filter(|x| two(x)).count(), 1, "the back edge");
    assert_eq!(real.len(), 3);
    assert!(canon.iter().any(two) && canon.iter().any(|x| !two(x)));
    let c = wf::check(&m).expect("checked");
    for back in [false, true] {
        let f = fallbacks(&c, &p, back).expect("built");
        assert_eq!((f.spans, f.paths), (0, 0), "back {back}");
    }
    let b = backward_fallbacks(&c, &p).expect("built");
    assert_eq!([b.spans, b.paths, b.links, b.transfers, b.exchs], [0; 5]);
}

/// Its simulation certificates prove, forward, backward and the backward
/// form, with its pairs' lemmas (each canonical placement's).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn crc32_threaded_certificates_prove() {
    use recant_smt::sim_backend::{backend, backend_back, backend_backward};
    let (m, p) = crc32();
    let c = wf::check(&m).expect("checked");
    let (_, canon) = pairs(&m, &p);
    let mut certs: Vec<_> = canon.iter().map(|x| lemma(x).expect("built")).collect();
    certs.extend([
        backend(&c, &p, "crc32 sim").expect("sim fwd"),
        backend_back(&c, &p, "crc32 sim inv").expect("sim inv"),
        backend_backward(&c, &p, "crc32 sim bwd").expect("sim bwd"),
    ]);
    let n = prove_all("crc32-threaded", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// Pairs whose two words are next to each other: `t` just after `s` (an
/// `if` with both arms empty, its join on the same or another register)
/// or `s` just after `t` (a loop with an empty body). Each lands on the
/// pair's other word, so the lemma's run ends at a landing by a cut once
/// it has stepped, not by a `HALT` word there.
const ADJACENT: [(&str, &str); 3] = [
    (
        "both arms empty",
        "x y\nprocedure main\n  if x then skip else skip fi x\n",
    ),
    (
        "both arms empty, join on y",
        "x y\nprocedure main\n  if x then skip else skip fi y\n",
    ),
    (
        "empty loop body",
        "i rem\nprocedure main\n  from i == 0 do skip loop skip until rem == 0\n",
    ),
];

fn adjacent() -> Vec<(&'static str, Module, Compiled)> {
    ADJACENT
        .into_iter()
        .map(|(name, src)| {
            let m = module(src);
            let c = wf::check(&m).expect("checked");
            let p = compile_mem(&c, MSIZE).expect("compiles");
            (name, m, p)
        })
        .collect()
}

/// Each adjacent pair is placed with its words next to each other, passes
/// the structural check, runs as the emulator says (forward to the end or
/// a false assertion, backward to the start) and runs no word of a pair
/// or a span in any simulation form. Light: no solver.
#[test]
fn adjacent_pairs_check_run_and_run_no_words() {
    // (store, whether the forward run ends): else a false assertion
    let stores: [&[([u32; 2], bool)]; 3] = [
        &[([0, 0], true), ([1, 4], true), ([7, 0], true)],
        &[
            ([0, 0], true),
            ([1, 1], true),
            ([1, 0], false),
            ([0, 5], false),
        ],
        &[([0, 0], true), ([0, 3], false), ([2, 0], false)],
    ];
    for ((name, m, p), stores) in adjacent().into_iter().zip(stores) {
        let (real, _) = pair(&m, &p);
        let (s, t) = (real.at[0], real.at[1]);
        assert!(s.abs_diff(t) == 1, "{name}: s {s}, t {t}:\n{}", p.asm);
        for (store, ends) in stores {
            let f = p.run(p.load(store, Dir::Forward), 10_000);
            let Outcome::Done(got) = f else {
                assert!(
                    !ends && matches!(f, Outcome::Assert(_)),
                    "{name} {store:?}: {f:?}"
                );
                continue;
            };
            assert!(ends, "{name} {store:?}: ends");
            assert_eq!(got[..2], store[..], "{name} {store:?}");
            let b = p.run(p.load(&got, Dir::Backward), 10_000);
            let Outcome::Done(back) = b else {
                panic!("{name} {store:?} backward: {b:?}")
            };
            assert_eq!(back[..2], store[..], "{name} {store:?} backward");
        }
        let c = wf::check(&m).expect("checked");
        for back in [false, true] {
            let f = fallbacks(&c, &p, back).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((f.spans, f.paths), (0, 0), "{name} back {back}");
        }
        let b = backward_fallbacks(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let ran = [b.spans, b.paths, b.links, b.transfers, b.exchs];
        assert_eq!(ran, [0; 5], "{name} backward form");
    }
}

/// Each adjacent pair's lemma and its program's three simulation
/// certificates prove.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn adjacent_pair_certificates_prove() {
    use recant_smt::sim_backend::{backend, backend_back, backend_backward};
    let mut certs = Vec::new();
    for (name, m, p) in adjacent() {
        let c = wf::check(&m).expect("checked");
        let (_, canon) = pair(&m, &p);
        certs.push(lemma(&canon).expect("built"));
        certs.push(backend(&c, &p, &format!("{name} sim")).expect("sim fwd"));
        certs.push(backend_back(&c, &p, &format!("{name} sim inv")).expect("sim inv"));
        certs.push(backend_backward(&c, &p, &format!("{name} sim bwd")).expect("sim bwd"));
    }
    let n = prove_all("adjacent-pairs", &certs, &|_, _| String::new());
    assert_eq!(n, certs.len());
}

/// Every start's cases hold of each machine exactly once (`once_each`:
/// each register live or parked, 0 or not): the real runs pass, and a
/// row left out or a row twice is refused. Light: no solver.
#[test]
fn a_pair_start_with_a_case_left_out_or_twice_is_refused() {
    use recant_smt::backend_flow_pair::once_each;
    for (name, m, p) in programs() {
        let (real, _) = pair(&m, &p);
        let regs = [real.inst.regs[0], real.inst.regs[1]];
        let r = runs(&real).expect("runs");
        let fwd = r.fwd.iter().map(|(_, v)| v);
        for cases in fwd.chain(r.back.iter().map(|(_, v)| v)) {
            once_each(&regs, cases).unwrap_or_else(|e| panic!("{name}: {e}"));
            for k in 0..cases.len() {
                let mut less = cases.clone();
                less.remove(k);
                assert!(once_each(&regs, &less).is_err(), "{name}: row {k} left out");
                let mut twice = cases.clone();
                twice.push(cases[k].clone());
                assert!(once_each(&regs, &twice).is_err(), "{name}: row {k} twice");
            }
        }
    }
}
