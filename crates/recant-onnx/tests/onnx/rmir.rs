//! The emitted programs, run: on the R-MIR interpreter forward and
//! backward against every committed ORT row, through `// run:` lines
//! (`recant_ast::runs`) on R-MIR and on PISA-T (the backend and the
//! emulator), and with `infer` alone, whose end parks the zeroed buffers
//! NullZero.

use crate::{CHAIN_ORT, DIGITS_ORT, Row, TIE_ORT, chain, conv_tie, digits, pools, rows, tie};
#[cfg(feature = "opt-in")]
use recant_ast::corebend::{Exec, exec_all};
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, MEMORY, Outcome, runs};
use recant_backend::exec::Outcome as Pisa;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::{self, State};
use recant_mir::ir::{Dir, Module};
use recant_mir::park::{Gives, Need, summaries};
use recant_onnx::Imported;

pub(crate) fn module(src: &str) -> Module {
    let p = recant_syntax::parse_checked(src).expect("the emitted program checks");
    recant_mir::lower::lower(&p).expect("and lowers")
}

/// The end store of a run on R-MIR and the steps it took.
fn run(c: &recant_mir::wf::Checked<'_>, dir: Dir, start: State) -> (State, u64) {
    let mut steps = 0u64;
    let end = interp::run_seen(c, dir, DEFAULT_FUEL, DEFAULT_BUDGET, start, |_| steps += 1);
    (end.expect("the run ends"), steps)
}

/// Run row `r` forward and back on R-MIR: the output words are ORT's, the
/// input and the ROM are kept, the hidden buffers and scratch words are 0,
/// and the backward run gives back the start exactly. The forward steps.
pub(crate) fn check(m: &Imported, c: &recant_mir::wf::Checked<'_>, r: &Row) -> u64 {
    let lay = &m.layout;
    let start = lay.store(&r.q[0], &m.rom);
    let state = State::flat(lay.vars.len(), &start).expect("a store");
    let (end, steps) = run(c, Dir::Forward, state);
    let words = end.words();
    let want: Vec<u32> =
        r.q.last()
            .expect("an output")
            .iter()
            .map(|q| *q as u32)
            .collect();
    assert_eq!(
        words[lay.output.clone()],
        want[..],
        "{} {}: output",
        r.kind,
        r.id
    );
    assert_eq!(
        words[lay.input.clone()],
        start[lay.input.clone()],
        "input kept"
    );
    let zeros = words[lay.hidden.clone()]
        .iter()
        .chain(&words[lay.scratch.clone()]);
    assert!(
        zeros.into_iter().all(|w| *w == 0),
        "hidden and scratch zero"
    );
    assert_eq!(words[lay.vars.len()..], m.rom.words[..], "ROM unchanged");
    let (back, back_steps) = run(c, Dir::Backward, end);
    assert_eq!(
        back.words(),
        start,
        "{} {}: backward restores the start",
        r.kind,
        r.id
    );
    assert_eq!(
        back_steps, steps,
        "the backward run mirrors the forward one"
    );
    steps
}

/// `infer` parks every hidden buffer and scratch word NullZero, needing
/// each live; every other word it keeps live (the convolution probe's
/// MaxPool buffers, and the pool probe's skip buffer, read by two stages).
#[test]
fn infer_parks_its_zeroed_buffers_null_zero() {
    for m in [digits(), tie(), chain(), conv_tie(), pools()] {
        let md = module(&m.source);
        let c = recant_mir::wf::check(&md).expect("well-formed");
        let (sums, _) = summaries(&c);
        let i = md
            .procs
            .iter()
            .position(|p| p.name == "infer")
            .expect("infer");
        let s = &sums.call[i];
        let lay = &m.layout;
        for (v, (need, gives)) in s.needs.iter().zip(&s.gives).enumerate() {
            let parked = lay.hidden.contains(&v) || lay.scratch.contains(&v);
            assert_eq!(*need, Need::Is(None), "{}: needed live", lay.vars[v]);
            let want = if parked { Some(true) } else { None };
            assert_eq!(*gives, Gives::Is(want), "{}", lay.vars[v]);
        }
    }
}

/// `main` without its `wakez`s is `infer` alone: the park check refuses it
/// (`main` must end live), but the interpreter runs it, and it ends with
/// every hidden and scratch word 0 and parked NullZero; the backward run
/// from there wakes them and gives back the start.
#[test]
fn infer_alone_ends_null_zero_and_runs_back() {
    let m = digits();
    let at = m.source.find("\nprocedure main").expect("main");
    let src = format!("{}\nprocedure main\n  call infer\n", &m.source[..at]);
    let md = module(&src);
    let c = recant_mir::wf::check(&md).expect("well-formed");
    let r = &rows(DIGITS_ORT)[0];
    let lay = &m.layout;
    let start = lay.store(&r.q[0], &m.rom);
    let (end, _) = run(
        &c,
        Dir::Forward,
        State::flat(lay.vars.len(), &start).expect("a store"),
    );
    for (v, park) in end.parks().iter().enumerate() {
        let parked = lay.hidden.contains(&v) || lay.scratch.contains(&v);
        assert_eq!(*park, parked.then_some(true), "{}", lay.vars[v]);
    }
    let (back, _) = run(&c, Dir::Backward, end);
    assert!(back.parks().iter().all(Option::is_none), "all live again");
    assert_eq!(back.words(), start);
}

/// A cheap representative: the first digit, every tie row and every chain
/// row.
#[test]
fn first_digit_tie_and_chain_rows_forward_and_back_on_rmir() {
    let m = digits();
    let md = module(&m.source);
    let c = recant_mir::wf::check(&md).expect("well-formed");
    let steps = check(&m, &c, &rows(DIGITS_ORT)[0]);
    assert!(steps > 0);
    let t = tie();
    let tm = module(&t.source);
    let tc = recant_mir::wf::check(&tm).expect("well-formed");
    for r in rows(TIE_ORT) {
        check(&t, &tc, &r);
    }
    let ch = chain();
    let cm = module(&ch.source);
    let cc = recant_mir::wf::check(&cm).expect("well-formed");
    for r in rows(CHAIN_ORT) {
        check(&ch, &cc, &r);
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_every_digits_row_matches_ort_on_rmir() {
    let _budget = recant_meter_budgets::budget!();
    let m = digits();
    let md = module(&m.source);
    let c = recant_mir::wf::check(&md).expect("well-formed");
    let rs = rows(DIGITS_ORT);
    let steps: Vec<u64> = rs.iter().map(|r| check(&m, &c, r)).collect();
    let (lo, hi) = (steps.iter().min(), steps.iter().max());
    eprintln!(
        "R-MIR forward steps per row: {lo:?}..={hi:?} over {} rows",
        rs.len()
    );
    assert_eq!(steps.len(), 101);
}

/// A run line: the start and the stated end, each `[vars] m [rom]`.
fn line(m: &Imported, start: &[u32], end: &[u32]) -> String {
    let n = m.layout.vars.len();
    let side = |s: &[u32]| {
        let w = |s: &[u32]| s.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        format!("[{}]{MEMORY}[{}]", w(&s[..n]), w(&s[n..]))
    };
    format!("// run: {} -> {}\n", side(start), side(end))
}

/// The end store ORT's row states.
fn stated(m: &Imported, r: &Row) -> (Vec<u32>, Vec<u32>) {
    let start = m.layout.store(&r.q[0], &m.rom);
    let mut end = start.clone();
    for (w, q) in end[m.layout.output.clone()]
        .iter_mut()
        .zip(r.q.last().expect("output"))
    {
        *w = *q as u32;
    }
    (start, end)
}

/// The emitted program without its `parkz` and `wakez` statements: the
/// backend parks only register-resident variables (at most
/// `recant_backend::regs::MAX_RESIDENT`, 21), and the digits program parks
/// 34 words, so PISA-T runs it without the parks, which only flag words
/// that are 0 there.
fn unparked(src: &str) -> String {
    let at = src.find("\nprocedure infer\n").expect("infer");
    let end = src.find("\nprocedure main\n").expect("main");
    let body = src[at + "\nprocedure infer\n  ".len()..end].trim_end();
    let kept: Vec<&str> = body
        .split(";\n  ")
        .filter(|s| !s.starts_with("parkz "))
        .collect();
    let head = &src[..at];
    format!(
        "{head}\nprocedure infer\n  {}\n\nprocedure main\n  call infer\n",
        kept.join(";\n  ")
    )
}

/// The emitted source of `m` with `// run:` lines for `rows`.
fn with_runs(m: &Imported, src: &str, picked: &[Row]) -> String {
    let mut out = src.to_string();
    for r in picked {
        let (start, end) = stated(m, r);
        out.push_str(&line(m, &start, &end));
    }
    out
}

/// A subset of rows as `// run:` lines appended to the emitted source,
/// read back by `recant_ast::runs`, each run forward and backward on
/// R-MIR (the program as emitted) and on PISA-T (the tie program as
/// emitted, the digits program [`unparked`]).
#[test]
#[ignore = "tier2"]
fn tier2_run_lines_pass_on_rmir_and_pisa_t() {
    let _budget = recant_meter_budgets::budget!();
    let digits_rows = rows(DIGITS_ORT);
    let picks = [
        (digits(), digits_rows[..3].to_vec(), true),
        (tie(), rows(TIE_ORT), false),
    ];
    for (m, picked, unpark) in picks {
        let src = with_runs(&m, &m.source, &picked);
        let md = module(&src);
        let c = recant_mir::wf::check(&md).expect("well-formed");
        let pisa_src = match unpark {
            true => with_runs(&m, &unparked(&m.source), &picked),
            false => src.clone(),
        };
        let pm = module(&pisa_src);
        let pc = recant_mir::wf::check(&pm).expect("well-formed");
        let compiled =
            recant_backend::compile_mem(&pc, m.rom.words.len() as u32).expect("compiles");
        let lines = runs(&src).expect("run lines");
        assert_eq!(
            (lines.len(), runs(&pisa_src).expect("run lines")),
            (picked.len(), lines.clone())
        );
        for run_line in lines {
            let Outcome::Ok(want) = &run_line.want else {
                panic!("a store")
            };
            let fwd = interp::run(
                &c,
                Dir::Forward,
                run_line.fuel,
                run_line.budget,
                &run_line.start,
            );
            assert_eq!(fwd.as_ref(), Ok(want), "R-MIR forward");
            let back = interp::run(&c, Dir::Backward, run_line.fuel, run_line.budget, want);
            assert_eq!(back, Ok(run_line.start.clone()), "R-MIR backward");
            let (mut f, mut b) = (0u64, 0u64);
            let out = compiled.run_seen(
                compiled.load(&run_line.start, EmuDir::Forward),
                50_000_000,
                |_| f += 1,
            );
            assert_eq!(out, Pisa::Done(want.clone()), "PISA-T forward");
            let out = compiled.run_seen(compiled.load(want, EmuDir::Backward), 50_000_000, |_| {
                b += 1
            });
            assert_eq!(out, Pisa::Done(run_line.start.clone()), "PISA-T backward");
            eprintln!(
                "PISA-T steps ({} vars): forward {f}, backward {b}",
                m.layout.vars.len()
            );
        }
    }
}

/// The tie program's run lines on core.bend's own `exec` (Bend 2), forward
/// and then the inverse back to the start. (The digits program's terms
/// pass Bend's bracket-depth limit, `corebend`.)
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn tie_run_lines_hold_on_core_bend() {
    let m = tie();
    let src = with_runs(&m, &m.source, &rows(TIE_ORT));
    let p = recant_syntax::parse(&src).expect("parses");
    let t = recant_ast::lower::lower(&p).expect("core terms");
    let lines = runs(&src).expect("run lines");
    let execs: Vec<Exec> = lines
        .iter()
        .map(|r| Exec {
            procs: t.procs.clone(),
            prog: t.prog.clone(),
            inverse: false,
            and_back: true,
            fuel: r.fuel,
            budget: r.budget,
            start: r.start.clone(),
            vars: t.vars,
        })
        .collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/core/core.bend");
    let core = std::fs::read_to_string(root).expect("core.bend");
    let got = exec_all(&core, &execs, "recant-onnx-bend").unwrap_or_else(|e| panic!("{e}"));
    for (r, got) in lines.iter().zip(&got) {
        assert_eq!(got[0], r.want, "forward");
        assert_eq!(
            got[1],
            Outcome::Ok(r.start.clone()),
            "the inverse gives back the start"
        );
    }
    assert_eq!(got.len(), 6);
}
