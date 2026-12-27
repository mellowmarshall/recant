//! The call code's transfers as their lemmas say in the simulation forms
//! (#418): a call's `SWAPBR`s into its callee and back, and `main`'s
//! `HALT` ([`recant_smt::backend_transfer`]).
//!
//! - **Counted** ([`fallbacks`]'s `transfers` and `exchs`): the transfer
//!   starts reached forward and the transfer ends reached backward, and
//!   the link `EXCH`s reached, whose words ran by the encoding, over every
//!   example and every memory program. Main: 68 and 110 transfers (40 and
//!   82 of calls, and 28 `HALT`s each: `backend-back-sim` counts its
//!   forward segments too), 8 and 16 `EXCH`s. Here: 0, pinned.
//! - **The lemmas**: every call's transfer lemma, every saving entry's and
//!   exit's link `EXCH` lemma and every program's `HALT` lemma proves,
//!   with park flags in a memory program (r31, and r30 for an `EXCH`,
//!   live).

use crate::backend_call_links::programs;
use crate::backend_memory_near::refuted;
use crate::proof_helpers::prove_all;
use recant_mir::wf;
use recant_smt::backend_struct;
use recant_smt::backend_transfer::{Transfer, exch_lemma, halt_lemma, lemma, transfers};
use recant_smt::cert::Certificate;
use recant_smt::sim_backend::fallbacks;
use recant_smt::sim_relation::Relation;

/// No transfer and no link `EXCH` runs by the encoding, forward or
/// backward, in any example or memory program. Light: about 1 s (builds
/// every program's simulation queries without a solver).
#[test]
fn every_call_transfer_runs_as_its_lemma() {
    let mut n = [0; 4];
    for (name, m, p) in programs() {
        let c = wf::check(&m).expect("checked");
        let f = fallbacks(&c, &p, false).unwrap_or_else(|e| panic!("{name}: {e}"));
        let b = fallbacks(&c, &p, true).unwrap_or_else(|e| panic!("{name}: {e}"));
        n[0] += f.transfers;
        n[1] += b.transfers;
        n[2] += f.exchs;
        n[3] += b.exchs;
        // the spans, paths and stretches stay as before
        assert_eq!((f.spans, f.paths, f.links), (0, 0, 0), "{name}");
    }
    println!(
        "transfers run by the encoding: forward {}, backward {}; link EXCHs forward {}, backward {}",
        n[0], n[1], n[2], n[3]
    );
    assert_eq!(n, [0, 0, 0, 0]);
}

/// Every program's call transfers, link `EXCH`s and `main`'s `HALT`, with
/// the program's words and memory flag ([`nested`] too: its `EXCH`s with
/// park flags).
fn lemmas(live: bool) -> Vec<(Transfer, Certificate)> {
    let mut out = Vec::new();
    let (nm, np) = nested();
    let all = programs()
        .into_iter()
        .chain([("nested".to_string(), nm, np)]);
    for (name, m, p) in all {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let prog = &p.program.machine.prog;
        let flags = p.uses_memory().then_some(live);
        for t in transfers(&r.flow_placed).expect("transfers") {
            out.push((t, lemma(prog, &t, flags).expect("built")));
        }
        let halt = Relation::of(&m, &p).expect("relation").codes[0].exit;
        let t = Transfer {
            site: halt,
            entry: halt,
            exit: halt,
        };
        out.push((t, halt_lemma(prog, halt, p.uses_memory()).expect("built")));
        let mem = (p.program.machine.mem.len(), p.layout.stack_start());
        for x in exchs(&r.flow_placed) {
            let t = Transfer {
                site: x,
                entry: x,
                exit: x,
            };
            out.push((t, exch_lemma(prog, x, mem, flags).expect("built")));
        }
    }
    out
}

/// The link `EXCH`s of the saving entries and exits of `placed`.
fn exchs(placed: &std::collections::BTreeSet<recant_smt::backend_flow::Placed>) -> Vec<u32> {
    let line = |f: &str| match f {
        "entry-save" => Some(2),
        "exit-save" => Some(0),
        _ => None,
    };
    placed
        .iter()
        .filter_map(|pl| Some(pl.at[0] + line(&pl.inst.flow)?))
        .collect()
}

/// Every transfer lemma and `HALT` lemma proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_call_transfer_lemma_proves() {
    let certs: Vec<Certificate> = lemmas(true).into_iter().map(|(_, c)| c).collect();
    assert!(certs.len() >= 20, "{} lemmas", certs.len());
    prove_all("call transfers", &certs, &|_, _| String::new());
}

/// A memory program whose procedure calls (a saving entry and exit, so
/// link `EXCH`s with park flags): `p` parks and wakes `a` around a call of
/// `q`, which adds `b` to `a`.
pub fn nested() -> (recant_mir::ir::Module, recant_backend::Compiled) {
    let m = crate::backend_memory_sim_near::parsed(
        "a b\nprocedure q\n  a += b\nprocedure p\n  park b;\n  call q;\n  wake b\nprocedure main\n  call p;\n  uncall p",
    );
    let p = recant_backend::compile(&wf::check(&m).expect("checked")).expect("compiles");
    assert!(p.uses_memory());
    (m, p)
}

/// Without r31's live premise, each memory program's transfer lemma is
/// refuted (a `SWAPBR` of a parked r31 stops with `TPark`), and without
/// r30's and r31's, each link `EXCH` lemma of [`nested`].
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_transfer_or_exch_lemma_without_its_live_link_is_refuted() {
    let mut n = 0;
    let mut all: Vec<(String, recant_mir::ir::Module, recant_backend::Compiled)> =
        crate::backend_memory::memory_programs();
    let (m, p) = nested();
    all.push(("nested".to_string(), m, p));
    for (name, m, p) in all {
        let c = wf::check(&m).expect("checked");
        let r = backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
        let prog = &p.program.machine.prog;
        for t in transfers(&r.flow_placed).expect("transfers") {
            refuted(&lemma(prog, &t, Some(false)).expect("built"));
            n += 1;
        }
        let mem = (p.program.machine.mem.len(), p.layout.stack_start());
        for x in exchs(&r.flow_placed) {
            refuted(&exch_lemma(prog, x, mem, Some(false)).expect("built"));
            n += 1;
        }
    }
    assert!(n >= 8, "{n} lemmas");
}

/// Real code changed in one word, each refuted by its lemma on the
/// program's words (the structural check would refuse each too): the
/// callee's entry `SWAPBR r29` for `SWAPBR r31` (the transfer jumps by a
/// free word), `main`'s `HALT` made `XORI r6, 0` (the run goes past it),
/// and a saving exit's `MXOR r31, [r30]` for its `EXCH` (the stack word
/// is read, not written back).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_word_of_the_call_code_is_refuted_by_its_lemma() {
    use crate::backend_memory_near::{changed, lines};
    let (m, p) = nested();
    let c = wf::check(&m).expect("checked");
    let r = backend_struct::check(&c, &p).expect("checked");
    let ts = transfers(&r.flow_placed).expect("transfers");
    let into_q = ts
        .iter()
        .find(|t| p.program.labels.get("p0_entry") == Some(&t.entry))
        .expect("a call of q");
    let near = changed(&p, &|a| {
        lines(a, "p0_entry: SWAPBR r31", "p0_entry: SWAPBR r29")
    });
    let flags = Some(true);
    refuted(&lemma(&near.program.machine.prog, into_q, flags).expect("built"));
    let halt = Relation::of(&m, &p).expect("relation").codes[0].exit;
    let near = changed(&p, &|a| {
        lines(a, "main_halt: HALT", "main_halt: XORI r6, 0")
    });
    refuted(&halt_lemma(&near.program.machine.prog, halt, true).expect("built"));
    let exit = p.program.labels["p1_exit"];
    let x = exchs(&r.flow_placed)
        .into_iter()
        .find(|x| *x < exit && exit - x <= 4)
        .expect("p's saving exit");
    let near = changed(&p, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        let mut out: Vec<String> = ls.iter().map(|l| l.to_string()).collect();
        out[asm_line(&ls, x)] = "    MXOR r31, [r30]".to_string();
        out.join("\n") + "\n"
    });
    let mem = (p.program.machine.mem.len(), p.layout.stack_start());
    refuted(&exch_lemma(&near.program.machine.prog, x, mem, flags).expect("built"));
}

/// The line of `asm` that holds the instruction at index `at` (every
/// line that is not blank, a comment, a directive or a lone label holds
/// one).
fn asm_line(ls: &[&str], at: u32) -> usize {
    let mut n = 0;
    for (j, l) in ls.iter().enumerate() {
        let body = l.split(';').next().unwrap_or("").trim();
        let body = body.rsplit_once(':').map_or(body, |(_, b)| b.trim());
        if body.is_empty() || body.starts_with('.') {
            continue;
        }
        if n == at {
            return j;
        }
        n += 1;
    }
    panic!("no line holds index {at}")
}
