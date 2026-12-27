//! The park-flag check (`recant_mir::park`, #350) on real programs.
//!
//! - Every example of spec/lang/examples is accepted, but the three of
//!   examples/memory written to stop with `SParked`, each rejected with
//!   the code of its mistake; every run line of an accepted example
//!   runs without `SParked`, forward and backward.
//! - The fixtures of tests/park: a line whose comment starts with a code
//!   (`// R-CHG-001 ...`) must get that diagnostic, on that line, and no
//!   other line any; a fixture with no such line is accepted and its run
//!   lines give their results, forward and back.
//! - Generated programs with park, wake and burn: for each one the check
//!   accepts, no run stops with `SParked`, forward or backward, from
//!   random stores.
//! - On every accepted program (examples, fixtures, generated ones) the
//!   backward walks, on which the `uncall` summaries rest, find no fault
//!   (`park::mirror`); and summaries that settled are a fixed point (one
//!   more `park::round` keeps them). Generated programs whose summaries do
//!   not settle are refused with `call-flags`.

use crate::support;

use recant_ast::diag::Code;
use recant_ast::runs::{Outcome, Run, runs};
use recant_ast::span::Lines;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::Dir;
use recant_mir::lower::{lower_contracted, lower_mapped};
use recant_mir::park;
use recant_mir::wf;
use std::path::PathBuf;
use support::{Case, all_examples, memory_programs, outcome, park_programs, programs};

/// The examples written to stop with `SParked`, and the codes of each
/// one's mistakes (park_stops.rc also never wakes the variable it parks).
const REJECTED: &[(&str, &[Code])] = &[
    ("park_cross.rc", &[Code::WakeMode]),
    ("park_stops.rc", &[Code::EndParked, Code::ParkedAccess]),
    ("parked_bounds.rc", &[Code::JoinFlags]),
];

/// The diagnostics of `src` as `(line, code)`, in source order.
fn diagnosed(name: &str, src: &str) -> Vec<(usize, Code)> {
    diagnosed_with(name, None, src)
}

fn diagnosed_with(name: &str, path: Option<&std::path::Path>, src: &str) -> Vec<(usize, Code)> {
    let parsed = match path {
        Some(p) => recant_syntax::contracts::parse_file(p, src),
        None => recant_syntax::contracts::parse(src),
    };
    let diagnostics = match parsed.and_then(|p| lower_contracted(&p)) {
        Ok((m, map)) => {
            let c = wf::check(&m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            park::diagnostics(&c, &map)
        }
        Err(ds) => ds,
    };
    let lines = Lines::new(src);
    diagnostics
        .iter()
        .map(|d| (lines.pos(d.span.start).line as usize, d.code))
        .collect()
}

/// Summaries that settled are a fixed point (one more round keeps them);
/// on a module the check accepts, the backward walks find no fault.
fn summaries_hold(name: &str, c: &wf::Checked, accepted: bool) {
    let (sums, moved) = park::summaries(c);
    if moved.is_empty() {
        assert_eq!(park::round(c, &sums), sums, "{name}: a fixed point");
    }
    if accepted {
        assert_eq!(park::mirror(c), [], "{name}: the backward walks");
    }
}

/// Run `src` as each run line says, forward and (when it finishes) back,
/// and say each outcome is the stated one and none is `SParked`.
fn runs_hold(name: &str, src: &str) {
    let runs = runs(src).unwrap_or_else(|e| panic!("{name}: {e}"));
    runs_hold_with(name, None, src, &runs);
}

fn runs_hold_with(name: &str, path: Option<&std::path::Path>, src: &str, runs: &[Run]) {
    let parsed = match path {
        Some(p) => recant_syntax::parse_file(p, src),
        None => recant_syntax::parse(src),
    };
    let p = parsed.unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let (m, _) = lower_mapped(&p).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let c = wf::check(&m).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    summaries_hold(name, &c, true);
    for r in runs {
        let start = r.start.clone();
        let got = run(&c, Dir::Forward, r.fuel, r.budget, &start);
        assert_ne!(got, Err(Stop::Parked), "{name}: {r:?}");
        assert_eq!(outcome(got.clone()), r.want, "{name}: {r:?}");
        if let Ok(end) = got {
            let back = run(&c, Dir::Backward, r.fuel, r.budget, &end);
            assert_ne!(back, Err(Stop::Parked), "{name}: back {r:?}");
            if !r.horizon {
                assert_eq!(back, Ok(start), "{name}: back {r:?}");
            }
        }
    }
}

#[test]
fn every_example_is_accepted_but_the_parked_stops() {
    let all = all_examples();
    for (file, _) in REJECTED {
        assert!(all.iter().any(|e| e.file == *file), "{file} is there");
    }
    for e in all.iter().filter(|e| !crate::programs::is_heavy_scoped(e)) {
        let got = diagnosed_with(&e.file, Some(&e.path), &e.src);
        match REJECTED.iter().find(|(f, _)| *f == e.file) {
            Some((_, codes)) => {
                let got: Vec<Code> = got.iter().map(|(_, c)| *c).collect();
                assert_eq!(got, *codes, "{}", e.file);
                // the run line that reaches the mistake stops there
                let stops = e.runs.iter().any(|r| r.want == stop("SParked"));
                assert!(stops, "{}: a run line stops with SParked", e.file);
            }
            None => {
                assert_eq!(got, [], "{}: accepted", e.file);
                runs_hold_with(&e.file, Some(&e.path), &e.src, &e.runs);
            }
        }
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: heavy scoped example sweep"]
fn heavy_scoped_examples_are_accepted_by_park_check() {
    let mut seen = 0;
    for e in all_examples()
        .into_iter()
        .filter(crate::programs::is_heavy_scoped)
    {
        let got = diagnosed_with(&e.file, Some(&e.path), &e.src);
        assert_eq!(got, [], "{}: accepted", e.file);
        runs_hold_with(&e.file, Some(&e.path), &e.src, &e.runs);
        seen += 1;
    }
    assert_eq!(seen, crate::programs::HEAVY_SCOPED.len());
}

fn stop(why: &str) -> Outcome {
    Outcome::Stop(why.to_string())
}

/// The fixtures of tests/park, sorted by name.
fn fixtures() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/park");
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .expect("tests/park exists")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .map(|p| {
            let name = p.file_name().map(|f| f.to_string_lossy().into_owned());
            let src = std::fs::read_to_string(&p).expect("readable");
            (name.unwrap_or_default(), src)
        })
        .collect();
    out.sort();
    out
}

/// The diagnostics a fixture's comments ask for, as `(line, code)`: a
/// statement line whose comment starts with a code identifier.
fn marked(src: &str) -> Vec<(usize, Code)> {
    let codes = recant_ast::diag::CODES;
    let mut out = Vec::new();
    for (i, line) in src.lines().enumerate() {
        let Some((code, note)) = line.split_once("//") else {
            continue;
        };
        let id = note.split_whitespace().next().unwrap_or_default();
        if code.trim().is_empty() {
            continue;
        }
        if let Some(row) = codes.iter().find(|r| r.code.id() == id) {
            out.push((i + 1, row.code));
        }
    }
    out
}

#[test]
fn each_fixture_gives_the_diagnostics_its_comments_name() {
    let all = fixtures();
    assert!(all.len() >= 16, "the fixtures are there: {}", all.len());
    let mut classes = std::collections::BTreeSet::new();
    for (name, src) in &all {
        let want = marked(src);
        assert_eq!(diagnosed(name, src), want, "{name}");
        classes.extend(want.iter().map(|(_, c)| *c));
        if want.is_empty() {
            assert!(!runs(src).expect("run lines").is_empty(), "{name}: runs");
            runs_hold(name, src);
        }
    }
    // every code of the family has a fixture
    let family: Vec<Code> = recant_ast::diag::CODES
        .iter()
        .filter(|r| r.kind == recant_ast::diag::Kind::Charge)
        .map(|r| r.code)
        .collect();
    assert_eq!(classes.into_iter().collect::<Vec<_>>(), family);
}

/// A fault of a program without its source has no line: the code, the
/// procedure and the R-MIR site.
#[test]
fn a_fault_without_source_names_the_procedure_and_site() {
    let src = &fixtures()
        .into_iter()
        .find(|(n, _)| n == "wake_live.rc")
        .expect("wake_live.rc")
        .1;
    let p = recant_syntax::parse(src).expect("parses");
    let (m, _) = lower_mapped(&p).expect("lowers");
    let c = wf::check(&m).expect("checked");
    let faults = park::check(&c).expect_err("rejected");
    let text = faults.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        text,
        [
            "R-CHG-002 wake-live: main block 0, instruction 1: `a` is live here, and this wake needs it parked"
        ]
    );
}

/// How the generated programs fared.
#[derive(Debug, Default)]
struct Tally {
    generated: usize,
    accepted: usize,
    rejected: usize,
    /// Rejected programs some run of which stops with `SParked`.
    rejected_parked: usize,
}

/// Check each case; run each accepted one forward from both stores and
/// backward from the other store and from the forward result.
fn tally(cases: &[Case]) -> Tally {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(cases.len().max(1));
    let chunk = cases.len().div_ceil(threads).max(1);
    let parts: Vec<Tally> = std::thread::scope(|s| {
        let handles: Vec<_> = cases
            .chunks(chunk)
            .enumerate()
            .map(|(ci, slice)| {
                let base = ci * chunk;
                s.spawn(recant_meter::carry(move || {
                    let mut t = Tally::default();
                    for (off, k) in slice.iter().enumerate() {
                        let i = base + off;
                        t.generated += 1;
                        let p =
                            recant_syntax::parse(&k.src).unwrap_or_else(|d| panic!("{i}: {d:?}"));
                        let (m, _) = lower_mapped(&p).unwrap_or_else(|d| panic!("{i}: {d:?}"));
                        let c = wf::check(&m).unwrap_or_else(|e| panic!("{i}: {e:?}"));
                        let go = |dir, s: &[u32]| run(&c, dir, k.fuel, k.budget, s);
                        let mut outs = vec![
                            go(Dir::Forward, &k.start),
                            go(Dir::Forward, &k.other),
                            go(Dir::Backward, &k.other),
                            go(Dir::Backward, &k.start),
                        ];
                        if let Ok(end) = outs[0].clone() {
                            outs.push(go(Dir::Backward, &end));
                        }
                        let parked = outs.contains(&Err(Stop::Parked));
                        let verdict = park::check(&c);
                        summaries_hold(&format!("{i}:\n{}", k.src), &c, verdict.is_ok());
                        match verdict {
                            Ok(()) => {
                                t.accepted += 1;
                                assert!(
                                    !parked,
                                    "{i}: accepted, yet a run stops with SParked:\n{}",
                                    k.src
                                );
                            }
                            Err(_) => {
                                t.rejected += 1;
                                t.rejected_parked += usize::from(parked);
                            }
                        }
                    }
                    t
                }))
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("park tally thread"))
            .collect()
    });
    let mut t = Tally::default();
    for p in parts {
        t.generated += p.generated;
        t.accepted += p.accepted;
        t.rejected += p.rejected;
        t.rejected_parked += p.rejected_parked;
    }
    t
}

fn check_accepted_generated_programs(
    scale: usize,
    min_paired: usize,
    min_random: usize,
    min_parked: usize,
) {
    let paired = tally(&park_programs(0x350_0001, 3000 / scale));
    let random = tally(&memory_programs(0x350_0002, 1500 / scale));
    let plain = tally(&programs(0x350_0003, 400 / scale));
    eprintln!("paired parks: {paired:?}\nrandom parks: {random:?}\nno parks: {plain:?}");
    assert_eq!(
        plain.accepted, plain.generated,
        "no park, nothing to reject"
    );
    assert!(paired.accepted >= min_paired, "{paired:?}");
    assert!(random.accepted >= min_random, "{random:?}");
    // the check rejects programs that do stop with SParked
    assert!(paired.rejected_parked >= min_parked && random.rejected_parked >= min_parked);
}

#[test]
fn accepted_generated_programs_sample_never_stops_parked() {
    check_accepted_generated_programs(10, 40, 8, 8);
}

#[test]
#[ignore = "tier2"]
fn tier2_accepted_generated_programs_never_stop_parked() {
    let _budget = recant_meter_budgets::budget!();
    check_accepted_generated_programs(1, 600, 100, 100);
}

/// Summaries that do not settle are refused: generated recursive programs
/// reach the round bound, and each such procedure gets `call-flags`.
fn check_unsettled_summaries(count: usize) {
    let mut unsettled = 0;
    for (i, k) in memory_programs(0x350_0002, count).iter().enumerate() {
        let p = recant_syntax::parse(&k.src).unwrap_or_else(|d| panic!("{i}: {d:?}"));
        let (m, _) = lower_mapped(&p).unwrap_or_else(|d| panic!("{i}: {d:?}"));
        let c = wf::check(&m).unwrap_or_else(|e| panic!("{i}: {e:?}"));
        let (_, moved) = park::summaries(&c);
        if moved.is_empty() {
            continue;
        }
        unsettled += 1;
        let faults = park::check(&c).expect_err("refused");
        for q in moved {
            let named = faults.iter().any(|f| {
                f.code == Code::CallFlags
                    && f.proc == Some(q)
                    && f.message.contains("do not settle")
            });
            assert!(named, "{i}: procedure {q} does not settle:\n{}", k.src);
        }
    }
    assert!(unsettled >= 1, "a generated program reaches the bound");
}

#[test]
fn unsettled_summaries_sample_are_refused() {
    check_unsettled_summaries(200);
}

#[test]
#[ignore = "tier2"]
fn tier2_unsettled_summaries_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    check_unsettled_summaries(1500);
}

/// The mutual uncall of tests/park/uncall_mutual.rc, called from `main`:
/// the check refuses it, and the run does stop with `SParked`, forward
/// and backward, once the fuel reaches the second `parkz`.
#[test]
fn a_called_mutual_uncall_is_refused_and_stops_parked() {
    let src = &fixtures()
        .into_iter()
        .find(|(n, _)| n == "uncall_mutual.rc")
        .expect("uncall_mutual.rc")
        .1
        .replace("  b += 1\n", "  call p;\n  uncall p\n");
    let p = recant_syntax::parse(src).expect("parses");
    let (m, _) = lower_mapped(&p).expect("lowers");
    let c = wf::check(&m).expect("checked");
    assert!(park::check(&c).is_err());
    for dir in [Dir::Forward, Dir::Backward] {
        assert_eq!(run(&c, dir, 8, 0, &[0, 0]), Err(Stop::Parked), "{dir:?}");
    }
}

/// `park::trace_main` agrees with `park::check` and records exact per-instruction
/// park flags across direct `park`/`wake`, `if` branches, and `call`/`uncall`.
#[test]
fn trace_main_records_flags_across_calls_and_branches() {
    let src = "\
cond a b
procedure p
  park b
procedure main
  call p;
  if cond then
    a += 1
  else
    a += 2
  fi cond;
  uncall p
";
    let p = recant_syntax::parse(src).expect("parses");
    let (m, _) = lower_mapped(&p).expect("lowers");
    let c = wf::check(&m).expect("checked");
    let trace = park::trace_main(&c).expect("trace");
    assert_eq!(trace.blocks.len(), m.main.blocks.len());
    assert_eq!(
        trace.sums.of(Dir::Forward, 0).gives[2],
        park::Gives::Is(Some(false))
    );
    assert_eq!(
        trace.sums.of(Dir::Backward, 0).gives[2],
        park::Gives::Is(None)
    );
    for (b, states) in m.main.blocks.iter().zip(&trace.blocks) {
        let states = states.as_ref().expect("all structured blocks reachable");
        assert_eq!(states.len(), b.body.len() + 1);
    }
    // Entry block starts all live; after `call p`, slot 2 (`b`) is parked.
    let begin_states = trace.blocks[0].as_ref().expect("entry");
    assert_eq!(begin_states[0], vec![None, None, None]);
    assert_eq!(begin_states.last(), Some(&vec![None, None, Some(false)]));
    // Both `if` arm bodies see `b` parked at entry; exit block wakes `b` via `uncall p`.
    let arm_count = trace
        .blocks
        .iter()
        .flatten()
        .filter(|st| {
            st[0] == vec![None, None, Some(false)]
                && st.last() == Some(&vec![None, None, Some(false)])
        })
        .count();
    assert!(
        arm_count >= 2,
        "expected both arms with b parked: {trace:?}"
    );
    let end_states = trace.blocks.last().and_then(|s| s.as_ref()).expect("end");
    assert_eq!(end_states.last(), Some(&vec![None, None, None]));

    // Rejected module returns the exact same faults as `park::check`.
    let bad_src = include_str!("../../../../spec/lang/examples/memory/park_stops.rc");
    let bp = recant_syntax::parse(bad_src).expect("parses");
    let (bm, _) = lower_mapped(&bp).expect("lowers");
    let bc = wf::check(&bm).expect("checked");
    assert_eq!(park::trace_main(&bc), Err(park::check(&bc).unwrap_err()));
}

#[test]
fn omitted_fi_park_wake_is_checked_by_park_pass() {
    let ok = "x y\nprocedure main\n  if x == 1 then\n    park x;\n    y += 1;\n    wake x\n  fi\n";
    let p = recant_syntax::parse_checked(ok).expect("parses");
    let (m, _) = lower_mapped(&p).expect("lowers");
    let c = wf::check(&m).expect("wf");
    park::check(&c).expect("balanced park/wake passes");
    let fwd = run(&c, Dir::Forward, 8, 8, &[1, 0]).expect("forward");
    assert_eq!(fwd, vec![1, 1]);
    assert_eq!(
        run(&c, Dir::Backward, 8, 8, &fwd).expect("backward"),
        vec![1, 0]
    );

    let bad = "x\nprocedure main\n  if x == 1 then\n    park x\n  fi\n";
    let bp = recant_syntax::parse_checked(bad).expect("syntax accepts");
    let (bm, map) = lower_mapped(&bp).expect("lowers");
    let bc = wf::check(&bm).expect("wf");
    let ds = park::diagnostics(&bc, &map);
    assert!(
        ds.iter()
            .any(|d| matches!(d.code, Code::JoinFlags | Code::ParkedAccess)),
        "expected JoinFlags or ParkedAccess, got {ds:?}"
    );
}

#[test]
fn two_proc_single_park_or_borrow_scc_worklist_matches_faults_and_trace() {
    let single_park_fault = r#"
vars a b

proc leaf
begin(%0, %1)
  %2 := park %0
  end(%2, %1)

proc mid
begin(%0, %1)
  (%2, %3) := call leaf(%0, %1)
  end(%2, %3)

proc main
begin(%0, %1)
  (%2, %3) := call mid(%0, %1)
  end(%2, %3)
"#;
    let m = recant_mir::parse::parse(single_park_fault).expect("parse");
    let c = wf::check(&m).expect("wf");
    let cl = wf::check_links(&m).expect("wf_links");
    let (sums, moved) = park::summaries(&c);
    assert!(moved.is_empty());
    assert_eq!(park::round(&c, &sums), sums);
    for call in &sums.call {
        assert_eq!(call.needs, [park::Need::Is(None), park::Need::Any]);
        assert_eq!(
            call.gives,
            [park::Gives::Is(Some(false)), park::Gives::Keeps(1)]
        );
    }
    let faults = park::check(&c).expect_err("main ends parked");
    assert_eq!(park::check_links(&cl), Err(faults.clone()));
    assert_eq!(park::trace_main(&c), Err(faults.clone()));
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0].code, Code::EndParked);
    assert_eq!(faults[0].proc, None);

    let single_park_balanced = r#"
vars a b

proc leaf
begin(%0, %1)
  %2 := park %0
  end(%2, %1)

proc mid
begin(%0, %1)
  (%2, %3) := call leaf(%0, %1)
  end(%2, %3)

proc main
begin(%0, %1)
  (%2, %3) := call mid(%0, %1)
  (%4, %5) := uncall mid(%2, %3)
  end(%4, %5)
"#;
    let bm = recant_mir::parse::parse(single_park_balanced).expect("parse");
    let bc = wf::check(&bm).expect("wf");
    let bcl = wf::check_links(&bm).expect("wf_links");
    assert_eq!(park::check(&bc), Ok(()));
    assert_eq!(park::check_links(&bcl), Ok(()));
    assert_eq!(park::mirror(&bc), []);
    let trace = park::trace_main(&bc).expect("trace");
    assert_eq!(trace.sums, sums);
    let live = vec![None, None];
    let parked = vec![Some(false), None];
    assert_eq!(
        trace.blocks[0],
        Some(vec![live.clone(), parked.clone(), live.clone()])
    );
    let (bar_sums, bars) = park::barriers_main(&bc).expect("barriers");
    assert_eq!(bar_sums, sums);
    assert_eq!(
        bars[0],
        Some(vec![live.clone(), parked, live.clone(), live])
    );

    let single_borrow_fault = r#"
vars a b

proc writer borrows 0
begin(%0, %1)
  %2 := %0 += 1
  end(%2, %1)

proc caller
begin(%0, %1)
  (%2, %3) := call writer(%0, %1)
  end(%2, %3)

proc main
begin(%0, %1)
  (%2, %3) := call caller(%0, %1)
  end(%2, %3)
"#;
    let rm = recant_mir::parse::parse(single_borrow_fault).expect("parse");
    let rc = wf::check(&rm).expect("wf");
    let rcl = wf::check_links(&rm).expect("wf_links");
    let (rsums, rmoved) = park::summaries(&rc);
    assert!(rmoved.is_empty());
    assert_eq!(park::round(&rc, &rsums), rsums);
    let rfaults = park::check(&rc).expect_err("borrow mutation");
    assert_eq!(park::check_links(&rcl), Err(rfaults.clone()));
    assert_eq!(park::trace_main(&rc), Err(rfaults.clone()));
    assert_eq!(rfaults.len(), 1);
    assert_eq!(rfaults[0].code, Code::BorrowMutation);
    assert_eq!(rfaults[0].proc, Some(0));

    let zero_park_link_perm = r#"
vars x y c

proc perm
begin(%0, %1, %2)
  if (%2 == 0) -> L0 L1 (%0, %1, %2)
L0(%3, %4, %5) <-
  -> L2(%4, %3, %5)
L1(%6, %7, %8) <-
  -> L3(%6, %7, %8)
L2 L3 (%9, %10, %11) <- if (%11 == 0)
  end(%9, %10, %11)

proc main
begin(%0, %1, %2)
  (%3, %4, %5) := call perm(%0, %1, %2)
  end(%3, %4, %5)
"#;
    let pm = recant_mir::parse::parse(zero_park_link_perm).expect("parse");
    let pc = wf::check(&pm).expect("wf");
    let pcl = wf::check_links(&pm).expect("wf_links");
    let pfaults = park::check(&pc).expect_err("link perm join fault");
    assert_eq!(park::check_links(&pcl), Err(pfaults.clone()));
    assert!(pfaults.iter().any(|f| f.code == Code::JoinFlags));

    let zero_park_io_burn = r#"
vars a b

proc worker
begin(%0, %1)
  %2 := burn %0
  %3 := in_exch %2
  %4 := out_commit %3
  end(%4, %1)

proc main
begin(%0, %1)
  (%2, %3) := call worker(%0, %1)
  end(%2, %3)
"#;
    let im = recant_mir::parse::parse(zero_park_io_burn).expect("parse");
    let ic = wf::check(&im).expect("wf");
    let icl = wf::check_links(&im).expect("wf_links");
    assert_eq!(park::check(&ic), Ok(()));
    assert_eq!(park::check_links(&icl), Ok(()));
    assert_eq!(park::mirror(&ic), []);
    let (isums, imoved) = park::summaries(&ic);
    assert!(imoved.is_empty());
    assert_eq!(park::round(&ic, &isums), isums);
    assert_eq!(isums.call[0], isums.uncall[0]);
    assert_eq!(isums.call[0].needs, [park::Need::Is(None), park::Need::Any]);
    assert_eq!(
        isums.call[0].gives,
        [park::Gives::Is(None), park::Gives::Keeps(1)]
    );
    let itrace = park::trace_main(&ic).expect("trace");
    assert_eq!(itrace.sums, isums);
    let live = vec![None, None];
    assert_eq!(itrace.blocks[0], Some(vec![live.clone(), live.clone()]));
    let (ibsums, ibars) = park::barriers_main(&ic).expect("barriers");
    assert_eq!(ibsums, isums);
    assert_eq!(ibars[0], Some(vec![live.clone(), live.clone(), live]));
}

#[test]
fn mutual_recursion_converges_and_oscillation_refuses_in_scc_worklist() {
    let converging_idle = "\
n x s

procedure leaf
  s += 1

procedure a
  if n == 0 then
    call leaf
  else
    n -= 1;
    call b;
    n += 1
  fi (n == 0) | (s == 0)

procedure b
  if n == 0 then
    call leaf
  else
    n -= 1;
    call a;
    n += 1
  fi (n == 0) | (s == 0)

procedure top
  call a

procedure main
  park x;
  call top;
  wake x
";
    let p = recant_syntax::parse(converging_idle).expect("parse");
    let (m, _) = lower_mapped(&p).expect("lower");
    let c = wf::check(&m).expect("wf");
    let cl = wf::check_links(&m).expect("wf_links");
    let (sums, moved) = park::summaries(&c);
    assert!(moved.is_empty());
    assert_eq!(park::round(&c, &sums), sums);
    assert_eq!(park::check(&c), Ok(()));
    assert_eq!(park::check_links(&cl), Ok(()));
    assert_eq!(park::mirror(&c), []);
    assert!(park::trace_main(&c).is_ok());
    assert!(park::barriers_main(&c).is_ok());

    let converging_parked_cycle = "\
n x s

procedure a
  if n == 0 then
    skip
  else
    n -= 1;
    park x;
    call b;
    wake x;
    n += 1
  fi (n == 0) | (s == 0)

procedure b
  if n == 0 then
    skip
  else
    n -= 1;
    wake x;
    s += 1;
    call a;
    park x;
    n += 1
  fi (n == 0) | (s == 0)

procedure main
  call a
";
    let p2 = recant_syntax::parse(converging_parked_cycle).expect("parse");
    let (m2, _) = lower_mapped(&p2).expect("lower");
    let c2 = wf::check(&m2).expect("wf");
    let cl2 = wf::check_links(&m2).expect("wf_links");
    let (sums2, moved2) = park::summaries(&c2);
    assert!(moved2.is_empty());
    assert_eq!(park::round(&c2, &sums2), sums2);
    assert_eq!(park::check(&c2), Ok(()));
    assert_eq!(park::check_links(&cl2), Ok(()));
    assert_eq!(park::mirror(&c2), []);

    let oscillating = "\
x

procedure a
  park x;
  call b

procedure b
  wake x;
  call a

procedure main
  call a
";
    let p3 = recant_syntax::parse(oscillating).expect("parse");
    let (m3, _) = lower_mapped(&p3).expect("lower");
    let c3 = wf::check(&m3).expect("wf");
    let cl3 = wf::check_links(&m3).expect("wf_links");
    let (_, moved3) = park::summaries(&c3);
    assert_eq!(moved3.len(), 2);
    let faults3 = park::check(&c3).expect_err("oscillating recursion refused");
    assert_eq!(park::check_links(&cl3), Err(faults3.clone()));
    for q in moved3 {
        let named = faults3.iter().any(|f| {
            f.code == Code::CallFlags && f.proc == Some(q) && f.message.contains("do not settle")
        });
        assert!(named);
    }
}
