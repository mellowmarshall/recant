//! Long calls and the far conditional jump on whole programs (#206): a
//! program over 32 K instructions whose calls are long both ways
//! (`call-up`, `call-down`, recant-backend's crate README, Long calls),
//! and a real program that needs the far conditional jump with the other
//! label's stub (`far-jump-or`). No lifted or suite function needs that
//! form (only `modexp16` has far forms, all far conditional entries), so
//! the real program is a spec/lang example: the ChaCha20 quarter round of
//! `chacha_quarter_round.rc`, read from the file, run 3000 times in the
//! `else` arm of a mode test. Each compiles, runs on the emulator as
//! R-MIR both ways, and passes the structural check; their flow and link
//! lemmas, and the long calls' simulation certificates, are proved with
//! Z3.

#[cfg(feature = "opt-in")]
use crate::proof_helpers::prove_all;
#[cfg(feature = "opt-in")]
use crate::support::{prove, z3};
#[cfg(feature = "opt-in")]
use recant_backend::exec::Outcome;
#[cfg(feature = "opt-in")]
use recant_backend::rules::flows::{FLOWS, Flow, LinkAdd};
use recant_backend::{Compiled, compile};
#[cfg(feature = "opt-in")]
use recant_emu::encoding::{decode, encode};
#[cfg(feature = "opt-in")]
use recant_emu::isa::Instr;
#[cfg(feature = "opt-in")]
use recant_emu::machine::Dir as EmuDir;
#[cfg(feature = "opt-in")]
use recant_mir::interp::run;
#[cfg(feature = "opt-in")]
use recant_mir::ir::Dir;
use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf;
#[cfg(feature = "opt-in")]
use recant_smt::backend_flow::Placed;
#[cfg(feature = "opt-in")]
use recant_smt::backend_rules::{flow_lemma, flow_lemma_with};
#[cfg(feature = "opt-in")]
use recant_smt::backend_struct::check;
#[cfg(feature = "opt-in")]
use recant_smt::cert::{self, Outcome as Proof};
#[cfg(feature = "opt-in")]
use recant_smt::sim_backend;
#[cfg(feature = "opt-in")]
use std::collections::BTreeMap;

/// The program of long calls: `main` calls `p`, two procedures of 20000
/// statements, and `q`, which calls `p` back across them. `main`'s calls
/// of `b` (its exit is past reach) and `q` are long forward, `q`'s call of
/// `p` long backward; `main`'s calls of `p` and `a` stay near.
#[cfg(feature = "opt-in")]
fn long_calls() -> (Module, Compiled) {
    let src = format!(
        "x y\nprocedure p\n  y += 1\nprocedure a\n  {f}\nprocedure b\n  {f}\nprocedure q\n  call p\nprocedure main\n  call p; call a; call b; call q\n",
        f = vec!["x+=1"; 20000].join(";")
    );
    let m = lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers");
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    (m, c)
}

/// The rounds of [`real_far`].
const ROUNDS: usize = 3000;

/// The real program: the quarter round of the spec/lang example
/// `chacha_quarter_round.rc` (its `main`'s statements), [`ROUNDS`] times
/// when the variable `mode` is not 0 (`m` is the memory's keyword), with the blocks laid out entry, join,
/// else, then (block order is layout only): neither label falls through,
/// and the conditional jump to `then` crosses the rounds, so it is far
/// with the other label's stub.
pub fn real_far() -> (Module, Compiled) {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/lang/examples/chacha_quarter_round.rc"
    );
    let text = std::fs::read_to_string(path).expect("the example");
    let (_, body) = text.split_once("procedure main\n").expect("its main");
    let round = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let src = format!(
        "a b c d mode\nprocedure main\n  if mode == 0 then skip else {} fi mode == 0\n",
        vec![round.as_str(); ROUNDS].join("; ")
    );
    let mut m = lower(&recant_syntax::parse(&src).expect("parses")).expect("lowers");
    let b = std::mem::take(&mut m.main.blocks);
    let [entry, then, other, join] = <[_; 4]>::try_from(b).expect("four blocks");
    m.main.blocks = vec![entry, join, other, then];
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    (m, c)
}

/// The flow instances of `c` by template.
#[cfg(feature = "opt-in")]
fn census(c: &Compiled) -> BTreeMap<&str, usize> {
    let mut by = BTreeMap::new();
    for f in &c.flows {
        *by.entry(f.inst.flow.as_str()).or_insert(0) += 1;
    }
    by
}

/// R-MIR and the emulator agree on `start`, forward and from the end
/// backward.
#[cfg(feature = "opt-in")]
fn agrees(m: &Module, c: &Compiled, start: &[u32]) {
    let checked = wf::check(m).expect("checked");
    let end = run(&checked, Dir::Forward, 64, 64, start).expect("R-MIR runs");
    let fwd = c.run(c.load(start, EmuDir::Forward), 10_000_000);
    assert_eq!(fwd, Outcome::Done(end.clone()), "forward from {start:x?}");
    let bwd = c.run(c.load(&end, EmuDir::Backward), 10_000_000);
    assert_eq!(bwd, Outcome::Done(start.to_vec()), "backward from {end:x?}");
}

/// The RFC 8439 2.1.1 start, with the mode.
#[cfg(feature = "opt-in")]
fn chacha(m: u32) -> Vec<u32> {
    vec![0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567, m]
}

/// Both programs: they are long, have the forms they are built for, run
/// as R-MIR both ways, and pass the structural check.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic long-calls verification"]
fn opt_in_long_calls_and_a_real_far_jump_run_and_match() {
    let (m, c) = long_calls();
    let by = census(&c);
    assert!(
        c.program.machine.prog.len() > 40_000,
        "{}",
        c.program.machine.prog.len()
    );
    assert_eq!(
        (by.get("call-up"), by.get("call-down")),
        (Some(&2), Some(&1)),
        "{by:?}"
    );
    assert_eq!(by.get("call"), Some(&2), "{by:?}");
    agrees(&m, &c, &[0, 0]);
    agrees(&m, &c, &[7, 0xffff_ffff]);
    let r = check(&wf::check(&m).expect("checked"), &c).unwrap_or_else(|e| panic!("{e}"));
    let links = r
        .flow_lemmas
        .iter()
        .filter(|p| p.inst.flow.starts_with("call-"));
    assert_eq!(links.count(), 3);
    let (m, c) = real_far();
    let by = census(&c);
    println!(
        "real far flows: {by:?}, {} words",
        c.program.machine.prog.len()
    );
    assert!(by.contains_key("far-jump-or"), "{by:?}");
    for s in [chacha(0), chacha(1)] {
        agrees(&m, &c, &s);
    }
    check(&wf::check(&m).expect("checked"), &c).unwrap_or_else(|e| panic!("{e}"));
}

/// Every flow and link lemma of both programs, and the long calls'
/// backend-sim and backend-back certificates, proved. The real program's
/// simulation certificates are not: its 3000 rounds of `ADD`, `XOR` and
/// `ROTL` on the same four words are one straight-line block whose terms
/// Z3 does not decide (undecided at the attempt limit), as for any
/// program whose block is that deep.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic long-calls SMT proof"]
fn opt_in_long_call_and_real_far_certificates_are_proved() {
    let progs = [long_calls(), real_far()];
    let mut lemmas = Vec::new();
    for (m, c) in &progs {
        let r = check(&wf::check(m).expect("checked"), c).unwrap_or_else(|e| panic!("{e}"));
        for pl in &r.flow_lemmas {
            lemmas.push(flow_lemma(pl).unwrap_or_else(|e| panic!("{pl:?}: {e}")));
        }
    }
    // the lemmas first: a wrong long call is refuted by its own lemma;
    // 5 branch pair and long call lemmas, and since #396 the stretch
    // lemmas of the other call code (main's stack, the entries and exits)
    assert_eq!(prove_all("long-calls", &lemmas, &|_, _| String::new()), 12);
    let (m, c) = &progs[0];
    let checked = wf::check(m).expect("checked");
    let certs = [
        sim_backend::backend(&checked, c, "long calls").expect("backend-sim"),
        sim_backend::backend_back(&checked, c, "long calls").expect("backend-back"),
    ];
    assert_eq!(prove_all("long-calls", &certs, &|_, _| String::new()), 2);
}

/// The long calls' backward form (#427: words alone, its spans undone as
/// effects from every machine): 10 MB of query, 244,280 rlimit, 0.3 GB
/// alone. Opt-in (the solver suite skips `opt_in_`), as it raised the
/// suite's peak on MSIGaming.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: 10 MB long-calls backward form (0.3 GB peak)"]
fn opt_in_the_long_calls_prove_the_backward_form() {
    let (m, c) = long_calls();
    let checked = wf::check(&m).expect("checked");
    let cert = sim_backend::backend_backward(&checked, &c, "long calls").expect("backward");
    assert_eq!(prove_all("long-calls", &[cert], &|_, _| String::new()), 1);
}

/// The long call of `c` named `name`, as its placed instance.
#[cfg(feature = "opt-in")]
fn placed(m: &Module, c: &Compiled, name: &str) -> Placed {
    let r = check(&wf::check(m).expect("checked"), c).unwrap_or_else(|e| panic!("{e}"));
    let pl = r.flow_lemmas.iter().find(|p| p.inst.flow == name);
    pl.expect("a long call").clone()
}

/// A wrong long call is refuted by its lemma: the template's offsets
/// changed (one word off going out, or the link restored one off), and an
/// instance whose code leaves the whole offset to one `ADDI` (no chunks:
/// the assembler takes the immediate and sign-extends it).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic long-calls SMT proof"]
fn opt_in_wrong_long_calls_are_refuted() {
    let (m, c) = long_calls();
    let z3 = z3();
    let refuted = |f: &Flow, pl: &Placed, what: &str| {
        let cert = flow_lemma_with(f, pl).expect("built");
        let v = prove(&z3, &cert).expect("decided");
        assert!(
            matches!(v.outcome, Proof::Refuted(_)),
            "{what}: {:?}",
            v.outcome
        );
        println!("refuted: {what}");
    };
    for name in ["call-up", "call-down"] {
        let pl = placed(&m, &c, name);
        let f = FLOWS.iter().find(|f| f.name == name).expect("in the table");
        for (k, add) in [(0, "{entry} - {site} + 1"), (1, "{exit} - {site} - 1")] {
            let mut links = f.links.to_vec();
            links[k] = LinkAdd { add, ..links[k] };
            let wrong = Flow {
                links: Box::leak(links.into_boxed_slice()),
                ..*f
            };
            refuted(&wrong, &pl, &format!("{name} stretch {k} adds {add}"));
        }
    }
    // without chunks: right where the entry offset fits (a call long only
    // for its exit offset), else wrong
    let r = check(&wf::check(&m).expect("checked"), &c).unwrap_or_else(|e| panic!("{e}"));
    let (mut wrong, mut assembled) = (0, 0);
    for pl in r
        .flow_lemmas
        .iter()
        .filter(|p| p.inst.flow.starts_with("call-"))
    {
        let mut short = pl.clone();
        short.inst.k = 0;
        let entry = i64::from(pl.outside[0].1);
        let site = i64::from(pl.at[0]) + i64::from(pl.inst.k / 32767) + 1;
        let fits = i16::try_from(entry - site).is_ok();
        match flow_lemma(&short) {
            Ok(cert) => {
                let v = cert::prove(&z3, &cert).expect("decided");
                let refuted = matches!(v.outcome, Proof::Refuted(_));
                assert_eq!(
                    refuted, !fits,
                    "{} without chunks: {:?}",
                    pl.inst.flow, v.outcome
                );
                assembled += 1;
                wrong += usize::from(refuted);
            }
            // the rest does not fit even the assembler's 16 bits
            Err(e) => {
                assert!(!fits, "{e}");
                println!("refused: {} without chunks: {e}", pl.inst.flow);
            }
        }
    }
    assert!(wrong >= 1 && assembled >= 2, "{wrong} of {assembled}");
}

/// An edit of a compiled program: a near miss.
#[cfg(feature = "opt-in")]
type Edit<'a> = &'a dyn Fn(&mut Compiled);

/// `c` with the immediate of its `ADDI` at `at` moved by `by`.
#[cfg(feature = "opt-in")]
fn addi_moved(c: &Compiled, at: usize, by: i16) -> Compiled {
    let mut c = c.clone();
    let w = &mut c.program.machine.prog[at];
    *w = match decode(*w) {
        Instr::Addi { d, imm } => encode(Instr::Addi {
            d,
            imm: imm.wrapping_add_signed(by),
        }),
        i => panic!("{at}: {i:?} is no ADDI"),
    };
    c
}

/// Near misses of the long calls, each refused by the structural check: a
/// long call's chunks changed, its template swapped for the other long
/// one or for the near call, and each `ADDI` of its code moved by one.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic long-calls verification"]
fn opt_in_near_misses_of_long_calls_are_refused() {
    let (m, c) = long_calls();
    let checked = wf::check(&m).expect("checked");
    let refused = |p: &Compiled, what: &str| match check(&checked, p) {
        Ok(_) => panic!("{what}: passed"),
        Err(e) => println!("refused: {what}: {e}"),
    };
    let mut cases: Vec<(String, Compiled)> = Vec::new();
    for name in ["call-up", "call-down"] {
        let i = c
            .flows
            .iter()
            .position(|f| f.inst.flow == name)
            .expect("a long call");
        let edits: [(&str, Edit); 4] = [
            ("one chunk more", &|p| p.flows[i].inst.k += 32767),
            ("one chunk less", &|p| p.flows[i].inst.k -= 32767),
            ("the other long template", &|p| {
                let other = if name == "call-up" {
                    "call-down"
                } else {
                    "call-up"
                };
                p.flows[i].inst.flow = other.into();
            }),
            ("the near template", &|p| {
                p.flows[i].inst.flow = "call".into();
                p.flows[i].inst.k = 0;
            }),
        ];
        for (what, edit) in edits {
            let mut p = c.clone();
            edit(&mut p);
            cases.push((format!("{name}: {what}"), p));
        }
        let pl = placed(&m, &c, name);
        let lines = pl
            .inst
            .piece_with(0, &|_, _, n| n.to_string())
            .expect("lines");
        let site = lines
            .iter()
            .position(|(d, _)| d.is_some())
            .expect("the site");
        for j in (0..lines.len()).filter(|j| *j != site) {
            for by in [-1, 1] {
                let at = pl.at[0] as usize + j;
                cases.push((format!("{name}: word {j} by {by}"), addi_moved(&c, at, by)));
            }
        }
    }
    recant_smt::cert_par::each(&cases, |(what, p)| refused(p, what));
    let misses = cases.len();
    println!("{misses} near misses refused");
    assert!(misses >= 2 * (4 + 2 * 5));
}
