//! Local arrays and copies (#503, `recant_lift::local`): the workload
//! suite's `chacha20::initial_state`, whose state rustc keeps in a 48-byte
//! `alloca` that two `llvm.memcpy`s fill and a third copies into the
//! return slot, lifts in all three crates that compile its source
//! (`workloads`, `kernels`, `arrays`), and runs equal to the workload's own
//! function on the R-MIR interpreter, the backend and the emulator,
//! forward and backward, and on core.bend; rustc's IR with one line
//! changed is refused by name (`tests/support/locals_ir.rs`, which
//! recant-smt's twin reads too).

use crate::support;

use crate::locals_ir;
use crate::locals_mutants;

use locals_ir::{PATHS, near_misses};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::{FUEL, Wrapped};
use recant_lift::{Contract, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::chacha20::initial_state;
use std::path::Path;
use support::words;

/// The IR of the crate `name` (one of [`PATHS`]' crates).
fn ir_of(name: &str) -> &'static str {
    static W: recant_meter::Once<String> = recant_meter::Once::new();
    static A: recant_meter::Once<String> = recant_meter::Once::new();
    let fixture = |f: &str| {
        format!(
            "{}/../recant-lift-kernels/src/{f}",
            env!("CARGO_MANIFEST_DIR")
        )
    };
    match name {
        "kernels" => support::ir::ir_host(),
        "arrays" => {
            A.get_or_init(|| support::ir::compile_crate_host(&fixture("arrays.rs"), "arrays", 0))
        }
        _ => W.get_or_init(|| {
            let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("workloads-chacha-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("tmpdir");
            let src = dir.join("lib.rs");
            std::fs::write(&src, locals_ir::root(env!("CARGO_MANIFEST_DIR"))).expect("the root");
            let text = support::ir::compile_crate_host(src.to_str().expect("utf8"), "workloads", 0);
            std::fs::remove_dir_all(&dir).ok();
            text
        }),
    }
}

fn lifted(path: &str) -> Lifted {
    let krate = path.split("::").next().unwrap_or_default();
    recant_lift::lift(ir_of(krate), path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The data memory of a call: the key's and the nonce's bytes as
/// little-endian words (the arrays' 32-bit width), then the constant
/// table's words.
fn memory(w: &Wrapped, key: &[u8; 32], nonce: &[u8; 12]) -> Vec<u32> {
    let le = |b: &[u8]| {
        b.chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().expect("4")))
            .collect::<Vec<_>>()
    };
    let mut mem = le(key);
    mem.extend(le(nonce));
    mem.extend(w.memory.arrays[2].init.clone().expect("the constant table"));
    mem
}

/// One run of the wrapped program: the start (the counter, the memory)
/// and the end it must have (the workload's 16 result words in their
/// outputs, the memory unchanged), on the interpreter, the backend and the
/// emulator, both ways. Returns both stores.
fn check(l: &Lifted, key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> (Vec<u32>, Vec<u32>) {
    check_words(l, key, counter, nonce, initial_state(key, counter, nonce))
}

/// [`check`] with the result words `want`; under the copy contract each
/// word the program reads stays in its input variable too.
fn check_words(
    l: &Lifted,
    key: &[u8; 32],
    counter: u32,
    nonce: &[u8; 12],
    want: [u32; 16],
) -> (Vec<u32>, Vec<u32>) {
    let w = l.memory.as_ref().expect("the data memory");
    let mem = memory(w, key, nonce);
    let mut start = w.store(l, &[counter]);
    start.extend_from_slice(&mem);
    let mut end = start.clone();
    if l.contract == Contract::Copy {
        for (word, x) in w.memory.words.iter().zip(&w.inputs) {
            end[*x] = mem[w.memory.address(word) as usize];
        }
    }
    for (k, r) in want.iter().enumerate() {
        end[l.outputs[k]] = *r;
    }
    let c = recant_mir::wf::check(&w.module).expect("checked");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "the park-flag check");
    assert_eq!(run(&c, Dir::Forward, FUEL, 64, &start), Ok(end.clone()));
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 100_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{dir:?}"),
            o => panic!("{dir:?}: {o:?}"),
        }
    }
    (start, end)
}

/// The inputs: RFC 8439 §2.3.2's (key 00..1f, counter 1, nonce
/// 000000090000004a00000000), zeros, ones, and 20 seeded ones.
fn inputs() -> Vec<([u8; 32], u32, [u8; 12])> {
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
    let mut out = vec![
        (key, 1, nonce),
        ([0; 32], 0, [0; 12]),
        ([0xff; 32], u32::MAX, [0xff; 12]),
    ];
    let ws = words(20 * 12, 503);
    for c in ws.chunks(12) {
        let bytes: Vec<u8> = c.iter().flat_map(|w| w.to_le_bytes()).collect();
        out.push((
            bytes[..32].try_into().expect("32"),
            c[11],
            bytes[32..44].try_into().expect("12"),
        ));
    }
    out
}

/// All three copies lift: no ancilla and no statement (the result words
/// are the inputs, consumed in place), three arrays (`key` 8 words,
/// `nonce` 3, the constant `expand 32-byte k` 4: `msize` 15), and run
/// equal to the workload's function at RFC 8439's vector and 22 more
/// inputs, both ways, on all three machines.
#[test]
fn initial_state_lifts_in_all_three_copies_and_runs() {
    for path in PATHS {
        let l = lifted(path);
        let w = l.memory.as_ref().expect("the data memory");
        println!("{path}: {:?} {:?}", l.contract, l.stats);
        assert_eq!(l.contract, Contract::Consume, "{path}");
        assert_eq!(
            (l.stats.ancillas, l.stats.compute, w.msize()),
            (0, 0, 15),
            "{path}"
        );
        let arrays: Vec<(&str, u32, u32)> = w
            .memory
            .arrays
            .iter()
            .map(|a| (a.param.as_str(), a.bytes, a.width))
            .collect();
        assert_eq!(
            &arrays[..2],
            &[("key", 32, 32), ("nonce", 12, 32)],
            "{path}"
        );
        assert_eq!(
            w.memory.arrays[2].init,
            Some(vec![0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574])
        );
        assert_eq!(l.outputs.len(), 16, "{path}");
        for (key, counter, nonce) in inputs() {
            check(&l, &key, counter, &nonce);
        }
    }
}

/// The kernels copy on core.bend's `exec` (Bend 2) at 4 starts: forward
/// then back, and backward from the workload function's end, give the
/// same stores as the interpreter. Run it with `cargo test -p recant-lift
/// --test locals -- --ignored core_bend`.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn initial_state_runs_on_core_bend() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    use recant_ast::runs::Outcome;
    let l = lifted("kernels::chacha20::initial_state");
    let w = l.memory.as_ref().expect("the data memory");
    let t = recant_ast::lower::lower(&w.program).expect("core terms");
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    for (key, counter, nonce) in inputs().into_iter().take(4) {
        let (start, end) = check(&l, &key, counter, &nonce);
        let exec = |inverse, and_back, from: &[u32]| Exec {
            procs: t.procs.clone(),
            prog: t.prog.clone(),
            inverse,
            and_back,
            fuel: FUEL,
            budget: 64,
            start: from.to_vec(),
            vars: t.vars,
        };
        execs.push(exec(false, true, &start));
        execs.push(exec(true, false, &end));
        want.push(vec![Outcome::Ok(end), Outcome::Ok(start.clone())]);
        want.push(vec![Outcome::Ok(start)]);
    }
    let core = include_str!("../../../../spec/core/core.bend");
    let got = exec_all(core, &execs, "recant-lift-locals").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
}

/// Each near miss of every copy is refused, naming its case.
fn check_local_near_misses(paths: &[&str], step: usize) {
    for &path in paths {
        let krate = path.split("::").next().unwrap_or_default();
        let misses = near_misses(ir_of(krate));
        assert_eq!(misses.len(), 58);
        let selected: Vec<_> = misses
            .iter()
            .enumerate()
            .filter(|(i, _)| *i == 0 || *i + 1 == misses.len() || i % step == 0)
            .map(|(_, nm)| nm)
            .collect();
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(selected.len().max(1));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let wrong: Vec<String> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    let (next, selected) = (&next, &selected);
                    s.spawn(recant_meter::carry(move || {
                        let mut bad = Vec::new();
                        loop {
                            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(nm) = selected.get(i) else { break };
                            match recant_lift::lift(&nm.ir, path) {
                                Ok(_) => bad.push(format!("{path}, {}: lifted", nm.what)),
                                Err(e) if !e.to_string().contains(&nm.lifter) => {
                                    bad.push(format!("{path}, {}: {e}", nm.what));
                                }
                                Err(_) => {}
                            }
                        }
                        bad
                    }))
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().expect("locals near-miss thread"))
                .collect()
        });
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}

#[test]
fn near_misses_of_local_arrays_and_copies_sample_are_refused() {
    check_local_near_misses(&PATHS[..1], 10);
}

#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_local_arrays_and_copies_are_refused() {
    let _budget = recant_meter_budgets::budget!();
    check_local_near_misses(&PATHS, 1);
}

/// v17 (#503's re-check): the entry label named `counter:` beside the
/// parameter `%counter`. LLVM has one namespace for labels and values, so
/// it rejects the text; the lifter lifted it (labels and values apart in
/// its reading) until #566, whose name table refuses it by name, as the
/// checker's does (recant-smt `one_name_is_defined_once_in_the_checkers_reading`).
#[test]
fn a_label_named_as_a_parameter_is_refused_by_name() {
    let path = PATHS[1];
    let [v17, ..] = locals_ir::names_twice(ir_of("kernels"));
    let e = recant_lift::lift(&v17, path).expect_err("v17");
    let want = "a local name defined twice in the function: `%counter`";
    assert!(e.to_string().contains(want), "{path}: {e}");
}

/// The last copy into a word is the one a copy out moves (#503's review):
/// `initial_state` with a second local array `%t` filled from the state,
/// then its first 16 bytes from the key's words 0 to 3, then copied out
/// (`locals_ir::last_copy_wins`). Every copy lifts it, and the result
/// words 0 to 3 are the key's words 0 to 3, on all three machines, both
/// ways.
#[test]
fn the_last_copy_into_a_word_wins() {
    for path in PATHS {
        let krate = path.split("::").next().unwrap_or_default();
        let ir = locals_ir::last_copy_wins(ir_of(krate));
        let l = recant_lift::lift(&ir, path).unwrap_or_else(|e| panic!("{path}: {e}"));
        for (key, counter, nonce) in inputs().into_iter().take(6) {
            let mut want = initial_state(&key, counter, &nonce);
            let (head, tail) = want.split_at_mut(4);
            head.copy_from_slice(&tail[..4]);
            check_words(&l, &key, counter, &nonce, want);
        }
    }
}

/// #503's second re-check: a metadata attachment, then a second
/// instruction, on an ordinary line (a `load`, an `add`, a `store`, a
/// `br`) is refused by the lifter (`crate::line`); the twin of recant-smt's
/// test. Each function lifts as rustc wrote it.
fn check_ordinary_misses(step: usize) {
    let arrays = ir_of("arrays");
    let kernels = ir_of("kernels");
    let misses = locals_ir::ordinary_misses(arrays, kernels);
    for (_, (path, _, ir)) in misses
        .iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i + 1 == misses.len() || i % step == 0)
    {
        let text = if path.starts_with("arrays") {
            arrays
        } else {
            kernels
        };
        assert!(
            recant_lift::lift(text, path).is_ok(),
            "{path} as rustc wrote it"
        );
        match recant_lift::lift(ir, path) {
            Ok(_) => panic!("{path}: lifted"),
            Err(e) => assert!(
                e.to_string().contains("a module line of no allowed kind"),
                "{path}: {e}"
            ),
        }
    }
}

#[test]
fn a_second_instruction_after_an_attachment_is_refused_sample() {
    check_ordinary_misses(8);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_second_instruction_after_an_attachment_is_refused() {
    let _budget = recant_meter_budgets::budget!();
    check_ordinary_misses(1);
}

fn check_real_line_mutants(paths: &[&str], step: usize, want_count: usize) {
    let mut n = 0;
    for &path in paths {
        let krate = path.split("::").next().unwrap_or_default();
        let mutants = locals_mutants::line_mutants(ir_of(krate));
        for (_, (what, ir, why)) in mutants
            .iter()
            .enumerate()
            .filter(|(i, _)| *i == 0 || *i + 1 == mutants.len() || i % step == 0)
        {
            match recant_lift::lift(ir, path) {
                Ok(_) => panic!("{path}, {what}: lifted"),
                Err(e) => assert!(e.to_string().contains(why), "{path}, {what}: {e}"),
            }
            n += 1;
        }
    }
    assert!(n >= want_count, "{n}");
}

#[test]
fn real_line_changed_by_a_token_sample_is_refused() {
    check_real_line_mutants(&PATHS[..1], 10, 5);
}

/// #503's fourth re-check, the gate's evidence: every line of each real
/// copy with a token more, its last token dropped, or its last operand a
/// constant expression (`locals_mutants::line_mutants`) is refused by the
/// lifter, by the gate's names; the twin of recant-smt's test.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic lifter workload sweep"]
fn every_real_line_changed_by_a_token_is_refused() {
    check_real_line_mutants(&PATHS, 1, 3 * 40);
}
