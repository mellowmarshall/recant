//! The `lower` certificates (crate README, Slice 5) on every procedure of
//! the examples, and the core reading they rest on.
//!
//! - The reading of core.bend's `exec` (`core_exec`) against the examples'
//!   stated results (the run lines, which Bend 2 checks in
//!   recant-syntax's `bend` test), the inverse after each finished run, and
//!   the R-MIR interpreter on more starts, fuels and budgets, forward and
//!   backward, every procedure as `main`.
//! - `lower` for every loop-free procedure, `lower-sim` for every
//!   procedure, built twice to the same text (no solver), then proved
//!   (the audit run checks the kept answers again). A refuted one fails with the first start where the
//!   interpreter and Bend 2 differ.
//! - Near misses, each changing the program and the stated labels
//!   together: the arms of an `if` swapped in the R-MIR with the labels
//!   stated for the swap (refuted, and the interpreter shows the program
//!   wrong); two loops' labels swapped in both (a renaming: proved); and
//!   wrong labels for a real program (refuted or refused).

use crate::proofs::prove_all;
use crate::support::{EXAMPLE_LOOPS, EXAMPLE_PROCEDURES, Example, as_main, examples, targets};
use crate::support::{RUN_LINES, solved, words, z3};
use recant_ast::corebend::{Exec, exec_all};
use recant_ast::lower::CoreTerms;
use recant_ast::runs::Outcome as Run;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Expr, Instr, Label, Link, Module, Proc, Value};
use recant_mir::wf;
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::core_exec;
use recant_smt::core_terms::{self, Core, Stmt, inv};
use recant_smt::lower_cert::lower;
use recant_smt::lower_pairing::{Labels, Pairing};
use recant_smt::machine::Code;
use recant_smt::model::{Response, Val, responses};
use recant_smt::rmir::{EncodeError, Target};
use recant_smt::sim_lower::{LowerError, lower_sim, lower_sim_with};
use recant_smt::smtlib::{Script, Sort, eq, lit};
use std::sync::Arc;

/// The fuels and budgets of the runs against the interpreter: a budget
/// equal to the fuel, below it and above it (a callee's loops get the
/// callee's fuel as their budget, `main`'s outermost loops the run's, so
/// only runs where the two differ check which one the reading takes).
const FUEL_BUDGET: [(u32, u32); 5] = [(4, 4), (3, 1), (2, 0), (5, 1), (2, 6)];

/// An example's core terms.
fn terms(ex: &Example) -> CoreTerms {
    recant_ast::lower::lower(&ex.program).unwrap_or_else(|d| panic!("{}: {d:?}", ex.file))
}

/// The core reading of an example.
fn core(ex: &Example) -> Core {
    core_terms::read(&terms(ex)).unwrap_or_else(|e| panic!("{}: {e}", ex.file))
}

/// The body of `target`.
fn body(core: &Core, target: Target) -> &Stmt {
    match target {
        Target::Main => &core.main,
        Target::Proc(i) => &core.procs[i],
    }
}

/// An interpreter result as a run line's.
fn outcome(r: Result<Vec<u32>, recant_mir::interp::Stop>) -> Run {
    match r {
        Ok(ws) => Run::Ok(ws),
        Err(why) => Run::Stop(why.name().to_string()),
    }
}

/// The core reading's outcomes of `term` of `core` with fuel and budget
/// `fb` from each start, one query.
fn read_runs(
    what: &str,
    core: &Core,
    term: &Stmt,
    fb: (u32, u32),
    starts: &[Vec<u32>],
) -> Vec<Run> {
    let mut s = Script::new();
    let x: Vec<String> = (0..core.vars)
        .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
        .collect();
    let o = core_exec::run(&mut s, core, fb, term, core_exec::Out::start(x.clone()))
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let mut names = vec![
        s.define("ok", Sort::Bool, &o.ok),
        s.define("assert", Sort::Bool, &eq(&o.stop, &Code::Assert.lit())),
    ];
    names.extend(o.store.iter().map(|w| s.define("o", Sort::Bv(32), w)));
    let mut q = s.text().to_string();
    for st in starts {
        q.push_str("(push 1)\n");
        for (xi, v) in x.iter().zip(st) {
            q.push_str(&format!("(assert {})\n", eq(xi, &lit(32, u64::from(*v)))));
        }
        q.push_str(&format!(
            "(check-sat)\n(get-value ({}))\n(pop 1)\n",
            names.join(" ")
        ));
    }
    let ans = solved(&q).unwrap_or_else(|e| panic!("{what}: {e}"));
    let rs = responses(&ans.stdout).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(rs.len(), 2 * starts.len(), "{what}: {}", ans.stdout);
    rs.chunks(2)
        .map(|pair| {
            let [Response::Status(sat), Response::Values(v)] = pair else {
                panic!("{what}: {pair:?}");
            };
            assert_eq!(sat, "sat", "{what}");
            let b = |i: usize| matches!(v[i].1, Val::Bool(true));
            match (b(0), b(1)) {
                (true, _) => Run::Ok(
                    v[2..]
                        .iter()
                        .map(|(_, w)| match w {
                            Val::Bv(w) => *w as u32,
                            Val::Bool(_) => panic!("{what}: a word"),
                        })
                        .collect(),
                ),
                (false, true) => Run::Stop("SAssert".to_string()),
                (false, false) => Run::Stop("SFuel".to_string()),
            }
        })
        .collect()
}

/// The core reading gives every example's stated results (which Bend 2
/// checks), and the inverse after each finished run gives its start back.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_core_reading_gives_the_stated_results() {
    let mut n = 0;
    for ex in examples() {
        let core = core(&ex);
        for r in &ex.runs {
            let what = format!("{} from {:?}", ex.file, r.start);
            let got = read_runs(
                &what,
                &core,
                &core.main,
                (r.fuel, r.budget),
                std::slice::from_ref(&r.start),
            );
            assert_eq!(got[0], r.want, "{what}");
            if let Run::Ok(end) = &got[0] {
                let back = read_runs(
                    &what,
                    &core,
                    &inv(&core.main),
                    (r.fuel, r.budget),
                    std::slice::from_ref(end),
                );
                assert_eq!(
                    back[0],
                    Run::Ok(r.start.clone()),
                    "{what}: the inverse after it"
                );
            }
            println!("core reading: {what} -> {:?}, as stated", got[0]);
            n += 1;
        }
    }
    assert_eq!(n, RUN_LINES, "the run lines");
}

/// Starts for a procedure of `n` variables: small words (so loops end),
/// then deterministic words.
fn starts(n: usize) -> Vec<Vec<u32>> {
    let mut out = vec![
        vec![0; n],
        (0..n as u32).collect(),
        (0..n as u32).map(|i| i % 3).collect(),
    ];
    out.push((0..n as u32).map(|i| (i + 1) % 4).collect());
    out.extend(
        words(4 * n + 1, 31)
            .chunks_exact(n)
            .take(4)
            .map(<[u32]>::to_vec),
    );
    out
}

/// The core reading agrees with the R-MIR interpreter on every procedure
/// of the examples, as `main`, forward and backward, from small and
/// deterministic starts, with each of [`FUEL_BUDGET`].
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_core_reading_agrees_with_the_interpreter() {
    let (mut runs, mut procs) = (0, 0);
    let mut seen = std::collections::BTreeSet::new();
    for ex in examples() {
        let core = core(&ex);
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            procs += 1;
            let alone = as_main(&ex.module, target);
            let ci = wf::check(&alone).expect("checked");
            let mut st = starts(core.vars);
            if target == Target::Main {
                st.extend(ex.runs.iter().map(|r| r.start.clone()));
            }
            for (dir, term) in [
                (Dir::Forward, body(&core, target).clone()),
                (Dir::Backward, inv(body(&core, target))),
            ] {
                for fb in FUEL_BUDGET {
                    let what = format!(
                        "{} {name} {dir:?} with fuel {} budget {}",
                        ex.file, fb.0, fb.1
                    );
                    let got = read_runs(&what, &core, &term, fb, &st);
                    for (s, g) in st.iter().zip(&got) {
                        let want = outcome(run(&ci, dir, fb.0, fb.1, s));
                        assert_eq!(g, &want, "{what} from {s:?}");
                        seen.insert(match g {
                            Run::Ok(_) => "ends".to_string(),
                            Run::Stop(why) => why.clone(),
                        });
                        runs += 1;
                    }
                }
            }
        }
    }
    println!(
        "core reading against the interpreter: {runs} runs of {procs} procedures agree; outcomes {seen:?}"
    );
    assert_eq!(procs, EXAMPLE_PROCEDURES);
    assert_eq!(seen.len(), 3, "ends, SAssert and SFuel all occur");
}

/// The `lower` certificates (loop-free procedures) and `lower-sim` ones
/// (every procedure), and the procedures `lower` refuses.
fn certificates() -> (Vec<Certificate>, Vec<Certificate>, usize) {
    let (mut whole, mut sim, mut refused) = (Vec::new(), Vec::new(), 0);
    for ex in examples() {
        let t = terms(&ex);
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            let what = format!("{} {name}", ex.file);
            match lower(&t, &c, target, &what) {
                Ok(cert) => whole.push(cert),
                Err(LowerError::Rmir(EncodeError::Loop { .. } | EncodeError::Recursion { .. })) => {
                    refused += 1
                }
                Err(e) => panic!("{what}: {e}"),
            }
            sim.push(lower_sim(&t, &c, target, &what).unwrap_or_else(|e| panic!("{what}: {e}")));
        }
    }
    (whole, sim, refused)
}

/// Every `lower` and `lower-sim` certificate is built, with the same text
/// when built twice (no solver); `lower` refuses exactly the procedures
/// with a loop or a recursive call.
#[test]
fn lower_queries_are_built_and_the_same_on_every_build() {
    let (a, b, refused) = certificates();
    let (x, y, _) = certificates();
    assert_eq!(a.len(), EXAMPLE_PROCEDURES - EXAMPLE_LOOPS, "lower");
    assert_eq!(
        refused, EXAMPLE_LOOPS,
        "lower refuses the loops and recursion"
    );
    assert_eq!(b.len(), EXAMPLE_PROCEDURES, "lower-sim");
    for (p, q) in a.iter().chain(&b).zip(x.iter().chain(&y)) {
        assert_eq!(p.query, q.query, "{}", p.name);
    }
}

/// What the interpreter and Bend 2 do, for a refuted certificate named
/// `file proc`: the first start where they differ (the counterexample's
/// words at each cut point, the run lines' starts, small words), forward
/// and backward.
fn confirm(cert: &Certificate, cex: &[(String, Val)]) -> String {
    let Some(ex) = examples()
        .into_iter()
        .find(|e| cert.name.starts_with(&format!("{} ", e.file)))
    else {
        return format!("no example for {}", cert.name);
    };
    let c = wf::check(&ex.module).expect("checked");
    let Some((_, target)) = targets(&c)
        .into_iter()
        .find(|(n, _)| cert.name.ends_with(&format!(" {n}")))
    else {
        return format!("no procedure for {}", cert.name);
    };
    let n = ex.module.vars.len();
    let mut st = Vec::new();
    for (name, _) in cex
        .iter()
        .filter(|(k, _)| k.ends_with("_x0") || k == "x0" || k == "y0")
    {
        let base = name.trim_end_matches('0');
        let ws: Vec<u32> = (0..n)
            .filter_map(|i| cex.iter().find(|(k, _)| *k == format!("{base}{i}")))
            .filter_map(|(_, v)| match v {
                Val::Bv(w) => Some(*w as u32),
                Val::Bool(_) => None,
            })
            .collect();
        if ws.len() == n {
            st.push(ws);
        }
    }
    if target == Target::Main {
        st.extend(ex.runs.iter().map(|r| r.start.clone()));
    }
    st.extend(starts(n));
    let t = terms(&ex);
    let alone = as_main(&ex.module, target);
    let ci = wf::check(&alone).expect("checked");
    let (fuel, budget) = (4, 4);
    let mut execs = Vec::new();
    let mut mir = Vec::new();
    for s in &st {
        for dir in [Dir::Forward, Dir::Backward] {
            // the procedure as `main` (fuel f, budget b) is a call of it
            // with one more unit of fuel and a budget equal to f
            let (prog, inverse, f, b) = match target {
                Target::Main => (t.prog.clone(), dir == Dir::Backward, fuel, budget),
                Target::Proc(i) => (
                    match dir {
                        Dir::Forward => format!("SCall{{{i}n}}"),
                        Dir::Backward => format!("SUncall{{{i}n}}"),
                    },
                    false,
                    fuel + 1,
                    fuel,
                ),
            };
            let fb = match target {
                Target::Main => (fuel, budget),
                Target::Proc(_) => (fuel, fuel),
            };
            execs.push(Exec {
                procs: t.procs.clone(),
                prog,
                inverse,
                and_back: false,
                fuel: f,
                budget: b,
                start: s.clone(),
                vars: t.vars,
            });
            mir.push((s.clone(), dir, outcome(run(&ci, dir, fb.0, fb.1, s))));
        }
    }
    let core_bend = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/core/core.bend"
    ))
    .expect("core.bend");
    // one scratch directory per certificate: the tests run at once in one
    // process, and the directory is named by the tag and the process
    let tag: String = format!("recant-smt-{:?}-{}", cert.claim, cert.name)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let bend = match exec_all(&core_bend, &execs, &tag) {
        Ok(b) => b,
        Err(e) => return format!("Bend 2 does not run: {e}"),
    };
    for ((s, dir, m), b) in mir.iter().zip(&bend) {
        if *m != b[0] {
            return format!(
                "from {s:?} {dir:?} (fuel {fuel}): the R-MIR interpreter gives {m:?}, Bend 2 {:?}",
                b[0]
            );
        }
    }
    format!(
        "the interpreter and Bend 2 agree on the {} starts",
        st.len()
    )
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lower_certificates_on_every_loop_free_procedure() {
    let (whole, _, refused) = certificates();
    let n = prove_all("lower", &whole, &confirm);
    println!("lower: {n} proved; {refused} with a loop or recursion are for lower-sim");
    assert_eq!(n, EXAMPLE_PROCEDURES - EXAMPLE_LOOPS);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn lower_simulation_certificates_on_every_procedure() {
    let (_, sim, refused) = certificates();
    let n = prove_all("lower-sim", &sim, &confirm);
    println!("lower-sim: {n} proved, {refused} of them with a loop or recursion");
    assert_eq!(n, EXAMPLE_PROCEDURES);
}

/// The example `file`, its procedure `name` as a target, its core terms
/// read, and its checked R-MIR module.
fn example(file: &str, name: &str) -> (Example, Target, Core) {
    let ex = examples().into_iter().find(|e| e.file == file).expect(file);
    let c = wf::check(&ex.module).expect("checked");
    let (_, target) = targets(&c)
        .into_iter()
        .find(|(n, _)| n == name)
        .expect(name);
    let core = core(&ex);
    (ex, target, core)
}

/// The R-MIR procedure of `target` in `m`, to change.
fn proc_mut(m: &mut Module, target: Target) -> &mut Proc {
    match target {
        Target::Main => &mut m.main,
        Target::Proc(i) => &mut m.procs[i],
    }
}

/// The certificate's outcome.
fn decide(cert: &Certificate) -> Outcome {
    cert::prove(&z3(), cert).expect("decided").outcome
}

/// Swap two labels of a fork link, when the link names them.
fn swap_fork(l: &mut Link, a: Label, b: Label) -> bool {
    match l {
        Link::Fork(f) if f.labels == [a, b] => {
            f.labels = [b, a];
            true
        }
        _ => false,
    }
}

/// Near miss, the program and its labels changed together: the arms of
/// `fib`'s `if` swapped in the R-MIR (the fork goes to the else-arm when
/// the condition holds, and the join's labels swap to match), with the
/// labels stated for the swap. The certificate is refuted, and the
/// interpreter shows that the program does not give the stated result.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn arms_swapped_with_their_labels_are_refuted() {
    let (ex, target, core) = example("fibonacci.rc", "fib");
    let mut m = ex.module.clone();
    let mut pairing = Pairing::of(body(&core, target));
    let Some(Labels::If(l)) = pairing.forms.get(&0).copied() else {
        panic!("fib's form 0 is its if");
    };
    let p = proc_mut(&mut m, target);
    let mut swapped = 0;
    for b in p.blocks.iter_mut().map(Arc::make_mut) {
        swapped += usize::from(swap_fork(&mut b.tail, l.then_in, l.else_in));
        swapped += usize::from(swap_fork(&mut b.head, l.then_out, l.else_out));
    }
    assert_eq!(swapped, 2, "the fork and the join");
    let mut s = l;
    (s.then_in, s.else_in, s.then_out, s.else_out) = (l.else_in, l.then_in, l.else_out, l.then_out);
    pairing.forms.insert(0, Labels::If(s));
    let c = wf::check(&m).expect("the swapped program is checked");
    let cert = lower_sim_with(
        &core,
        &c,
        target,
        &pairing,
        "fib, arms swapped with their labels",
    )
    .expect("built");
    let Outcome::Refuted(cex) = decide(&cert) else {
        panic!("not refuted");
    };
    let r = &ex.runs[0];
    let got = outcome(run(&c, Dir::Forward, r.fuel, r.budget, &r.start));
    println!(
        "near miss refuted: arms swapped with their labels ({} inputs); the interpreter: {:?} -> {got:?}, stated {:?}",
        cex.len(),
        r.start,
        r.want
    );
    assert_ne!(got, r.want, "the swapped program is wrong");
}

/// A renaming is no error: `nested_loops.rc main` with its two loops'
/// labels exchanged in the R-MIR and in the stated labels is proved; with
/// the exchange in the program only, it is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn two_loops_renamed_together_are_proved_and_apart_refuted() {
    let (ex, target, core) = example("nested_loops.rc", "main");
    let pairing = Pairing::of(body(&core, target));
    let (Some(Labels::Loop(a)), Some(Labels::Loop(b))) = (
        pairing.forms.get(&0).copied(),
        pairing.forms.get(&1).copied(),
    ) else {
        panic!("two loops");
    };
    let la = [a.entry, a.back, a.out, a.ret];
    let lb = [b.entry, b.back, b.out, b.ret];
    let rename = |l: Label| {
        la.iter()
            .position(|x| *x == l)
            .map(|i| lb[i])
            .or_else(|| lb.iter().position(|x| *x == l).map(|i| la[i]))
            .unwrap_or(l)
    };
    let mut m = ex.module.clone();
    for blk in proc_mut(&mut m, target)
        .blocks
        .iter_mut()
        .map(Arc::make_mut)
    {
        for link in [&mut blk.head, &mut blk.tail] {
            match link {
                Link::Jump(l, _) => *l = rename(*l),
                Link::Fork(f) => f.labels = f.labels.map(rename),
                Link::Ends(_) => {}
            }
        }
    }
    let c = wf::check(&m).expect("the renamed program is checked");
    let mut together = pairing.clone();
    together.forms.insert(0, Labels::Loop(b));
    together.forms.insert(1, Labels::Loop(a));
    let cert = lower_sim_with(&core, &c, target, &together, "nested loops renamed").expect("built");
    assert_eq!(decide(&cert), Outcome::Proved, "a renaming with its labels");
    let apart = lower_sim_with(
        &core,
        &c,
        target,
        &pairing,
        "nested loops renamed, labels not",
    )
    .expect("built");
    let Outcome::Refuted(cex) = decide(&apart) else {
        panic!("the renamed program with the old labels is not refuted");
    };
    println!(
        "renaming proved with its labels; without them refuted ({} inputs)",
        cex.len()
    );
}

/// Wrong labels for real programs fail: `sum_loop.rc main` with its loop's
/// entry and return to the top exchanged (refused: the loop's frames would
/// not follow core.bend's), and `fibonacci.rc fib` with the arms' entries
/// exchanged (refuted).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_labels_for_real_programs_fail() {
    let (ex, target, core) = example("sum_loop.rc", "main");
    let c = wf::check(&ex.module).expect("checked");
    let mut p = Pairing::of(body(&core, target));
    let Some(Labels::Loop(mut l)) = p.forms.get(&0).copied() else {
        panic!("a loop");
    };
    (l.entry, l.back) = (l.back, l.entry);
    p.forms.insert(0, Labels::Loop(l));
    let e = lower_sim_with(&core, &c, target, &p, "sum_loop, top labels exchanged")
        .expect_err("refused");
    println!("near miss refused: a loop's entry and back exchanged: {e}");

    let (ex, target, core) = example("fibonacci.rc", "fib");
    let c = wf::check(&ex.module).expect("checked");
    let mut p = Pairing::of(body(&core, target));
    let Some(Labels::If(mut l)) = p.forms.get(&0).copied() else {
        panic!("an if");
    };
    (l.then_in, l.else_in) = (l.else_in, l.then_in);
    p.forms.insert(0, Labels::If(l));
    let cert = lower_sim_with(&core, &c, target, &p, "fib, arm entries exchanged").expect("built");
    let Outcome::Refuted(cex) = decide(&cert) else {
        panic!("not refuted");
    };
    println!(
        "near miss refuted: an if's arm entries exchanged ({} inputs)",
        cex.len()
    );
}

/// The checker of a wrong program: `chacha_quarter_round.rc main` as the
/// R-MIR of the inverse program's core terms is refuted by both
/// certificates (a negative control), and the interpreter and the core
/// reading disagree on the counterexample of `lower`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_quarter_round_against_its_inverse_is_refuted() {
    let (fwd, _, _) = example("chacha_quarter_round.rc", "main");
    let (back, _, _) = example("chacha_quarter_round_inverse.rc", "main");
    let c = wf::check(&fwd.module).expect("checked");
    let t = terms(&back);
    for cert in [
        lower(&t, &c, Target::Main, "quarter round as its inverse").expect("built"),
        lower_sim(&t, &c, Target::Main, "quarter round as its inverse, sim").expect("built"),
    ] {
        let Outcome::Refuted(cex) = decide(&cert) else {
            panic!("{}: not refuted", cert.name);
        };
        println!(
            "negative control refuted: {} ({} inputs)",
            cert.name,
            cex.len()
        );
    }
}

/// A program for the words no example reaches, and for a call's words: shifts
/// by 31, 32 and 40, a rotation by 33 (its low 5 bits), an unsigned
/// compare, and a loop whose body calls `p`, changes `x`, and undoes `p`
/// on the changed words.
const WORDS: &str = "x y z i n s
procedure p
  z += x * y
procedure main
  s ^= x << 32;
  s += y >> 40;
  s ^= x << 31;
  s -= y >> 1;
  z rotl= 33;
  s ^= x < y;
  from i == 0 do
    i += 1;
    call p;
    x ^= y;
    uncall p
  loop
    skip
  until i == n
";

/// [`WORDS`] parsed and lowered both ways.
fn words_program() -> (CoreTerms, Module) {
    let p = recant_syntax::parse(WORDS).unwrap_or_else(|d| panic!("{d:?}"));
    let t = recant_ast::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    (t, m)
}

/// Starts of [`WORDS`] whose loop ends within budget 4 (`n` is 1 to 3) and
/// whose words have the high bit set.
fn words_starts() -> Vec<Vec<u32>> {
    vec![
        vec![0x8000_0003, 0xffff_fff0, 7, 0, 1, 0],
        vec![5, 0x8000_0001, 0x1234_5678, 0, 2, 9],
        vec![0xdead_beef, 3, 0, 0, 3, 0],
    ]
}

/// The outcomes Bend 2 gives for `main` of `t` with fuel 4 and budget 4,
/// forward and backward, from each start.
fn bend_runs(t: &CoreTerms, starts: &[Vec<u32>], tag: &str) -> Vec<Run> {
    let execs: Vec<Exec> = starts
        .iter()
        .flat_map(|s| {
            [false, true].map(|inverse| Exec {
                procs: t.procs.clone(),
                prog: t.prog.clone(),
                inverse,
                and_back: false,
                fuel: 4,
                budget: 4,
                start: s.clone(),
                vars: t.vars,
            })
        })
        .collect();
    let core_bend = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/core/core.bend"
    ))
    .expect("core.bend");
    exec_all(&core_bend, &execs, tag)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|o| o[0].clone())
        .collect()
}

/// The words no example reaches: on [`WORDS`] the core reading gives Bend
/// 2's outcomes, forward and backward; and its `lower` and `lower-sim`
/// certificates are proved.
#[test]
#[ignore = "needs Bend 2 and Z3 (scripts/smt/setup.sh)"]
fn shifts_of_32_and_more_agree_with_bend_and_are_certified() {
    let (t, m) = words_program();
    let core = core_terms::read(&t).expect("read");
    let st = words_starts();
    let bend = bend_runs(&t, &st, "recant-smt-lower-words");
    let fwd = read_runs("words", &core, &core.main, (4, 4), &st);
    let back = read_runs("words back", &core, &inv(&core.main), (4, 4), &st);
    for (i, s) in st.iter().enumerate() {
        assert_eq!(fwd[i], bend[2 * i], "forward from {s:x?}");
        assert_eq!(back[i], bend[2 * i + 1], "backward from {s:x?}");
        assert!(matches!(fwd[i], Run::Ok(_)), "the loop ends from {s:x?}");
    }
    let c = wf::check(&m).expect("checked");
    let mut certs = vec![lower(&t, &c, Target::Proc(0), "words p").expect("built")];
    for (name, target) in targets(&c) {
        certs.push(lower_sim(&t, &c, target, &format!("words {name}")).expect("built"));
    }
    for cert in &certs {
        assert_eq!(decide(cert), Outcome::Proved, "{}", cert.name);
    }
    println!(
        "words: the core reading gives Bend's {} outcomes; {} certificates proved",
        bend.len(),
        certs.len()
    );
}

/// `e` with value `a` read as `b`.
fn rename_expr(e: &mut Expr, a: Value, b: Value) {
    match e {
        Expr::Val(v) if *v == a => *v = b,
        Expr::Bin(_, x, y) => {
            rename_expr(x, a, b);
            rename_expr(y, a, b);
        }
        Expr::Not(x) | Expr::Shift(_, x, _) => rename_expr(x, a, b),
        _ => {}
    }
}

/// Drop the first update that stands between two calls of one block, as a
/// lowering that loses a statement would: the next instructions read the
/// update's source in place of its result. The program's words then differ
/// only in what the second call is given.
fn drop_between_calls(p: &mut Proc) -> bool {
    for blk in p.blocks.iter_mut().map(Arc::make_mut) {
        for k in 1..blk.body.len().saturating_sub(1) {
            let calls = |i: &Instr| matches!(i, Instr::Call { .. });
            let (before, after) = (calls(&blk.body[k - 1]), calls(&blk.body[k + 1]));
            let Instr::Update { dst, src, .. } = blk.body[k].clone() else {
                continue;
            };
            if !(before && after) {
                continue;
            }
            blk.body.remove(k);
            let swap = |v: &mut Value| {
                if *v == dst {
                    *v = src;
                }
            };
            for i in &mut blk.body[k..] {
                match i {
                    Instr::Update { src: s, e, .. } => {
                        swap(s);
                        rename_expr(e, dst, src);
                    }
                    Instr::Swap { src: (x, y), .. } => {
                        swap(x);
                        swap(y);
                    }
                    Instr::Call { args, .. } => args.edit(|l| l.iter_mut().for_each(swap)),
                    Instr::Mem { src: s, addr, .. } => {
                        swap(s);
                        rename_expr(addr, dst, src);
                    }
                    Instr::Flag { src: s, .. } => swap(s),
                }
            }
            match &mut blk.tail {
                Link::Ends(vs) | Link::Jump(_, vs) => vs.edit(|l| l.iter_mut().for_each(swap)),
                Link::Fork(f) => {
                    f.values.edit(|l| l.iter_mut().for_each(swap));
                    rename_expr(&mut f.cond, dst, src);
                }
            }
            return true;
        }
    }
    false
}

/// Near miss, a program wrong only in a call's words: the update between
/// `call` and `uncall` dropped from the R-MIR of `dot_product.rc main` and
/// of [`WORDS`]' `main` (in its loop), with the labels the lowering states
/// for it (the drop leaves them as they are). A call summary that matched
/// any call of the procedure would hide it; `lower-sim` refutes both, and
/// the interpreter and Bend 2 show both programs wrong.
#[test]
#[ignore = "needs Bend 2 and Z3 (scripts/smt/setup.sh)"]
fn a_call_given_the_wrong_words_is_refuted() {
    let (ex, target, _) = example("dot_product.rc", "main");
    let mut m = ex.module.clone();
    assert!(
        drop_between_calls(proc_mut(&mut m, target)),
        "dot_product main"
    );
    let c = wf::check(&m).expect("checked");
    let cert = lower_sim(
        &terms(&ex),
        &c,
        target,
        "dot_product main, the copy dropped",
    )
    .expect("built");
    assert!(matches!(decide(&cert), Outcome::Refuted(_)), "dot_product");
    let r = &ex.runs[0];
    let got = outcome(run(&c, Dir::Forward, r.fuel, r.budget, &r.start));
    assert_ne!(got, r.want, "the interpreter shows dot_product wrong");
    println!(
        "near miss refuted: dot_product main, the copy dropped; the interpreter: {got:?}, stated {:?}",
        r.want
    );

    let (t, m) = words_program();
    let mut m = m;
    assert!(drop_between_calls(&mut m.main), "the loop's update");
    let c = wf::check(&m).expect("checked");
    let core = core_terms::read(&t).expect("read");
    let pairing = Pairing::of(&core.main);
    let cert = lower_sim_with(
        &core,
        &c,
        Target::Main,
        &pairing,
        "words main, x ^= y dropped",
    )
    .expect("built");
    assert!(matches!(decide(&cert), Outcome::Refuted(_)), "the loop");
    let st = words_starts();
    let bend = bend_runs(&t, &st, "recant-smt-lower-call-words");
    let wrong = st
        .iter()
        .enumerate()
        .find(|(i, s)| outcome(run(&c, Dir::Forward, 4, 4, s)) != bend[2 * i]);
    let (i, s) = wrong.expect("a start where the interpreter and Bend 2 differ");
    println!(
        "near miss refuted: the loop's x ^= y dropped; from {s:x?} the interpreter gives {:?}, Bend 2 {:?}",
        outcome(run(&c, Dir::Forward, 4, 4, s)),
        bend[2 * i]
    );
}

/// A procedure called twice in a row, the second time on the first call's
/// words.
const TWICE: &str = "x y
procedure p
  x += 1
procedure main
  call p;
  call p
";

/// A callee is a function of its words on both sides: `call p; call p` is
/// proved by `lower` and `lower-sim` (review of #148: with a free outcome
/// for each R-MIR call, the second core call could take the first R-MIR
/// call's outcome when its words were equal, and `lower-sim` refuted this
/// right program).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_procedure_called_twice_is_proved() {
    let p = recant_syntax::parse(TWICE).unwrap_or_else(|d| panic!("{d:?}"));
    let t = recant_ast::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let c = wf::check(&m).expect("checked");
    for (name, target) in targets(&c) {
        for cert in [
            lower(&t, &c, target, &format!("twice {name}")).expect("built"),
            lower_sim(&t, &c, target, &format!("twice {name}, sim")).expect("built"),
        ] {
            assert_eq!(decide(&cert), Outcome::Proved, "{}", cert.name);
        }
    }
}
