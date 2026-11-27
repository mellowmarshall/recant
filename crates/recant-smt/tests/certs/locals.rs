//! Local arrays and copies (#503, `recant_smt::llvm_alloca`) on the
//! trusted side: the checker's own reading of `chacha20::initial_state`
//! (a 48-byte `alloca`, three `llvm.memcpy`s) in its three copies reads
//! what the lifter lifts, its near misses (`tests/support/locals_ir.rs`)
//! are refused by name, and the certificates prove: the structural check,
//! `lift-sim`, the whole-run `lift`, `lift-mem` (the moves), `lower-sim` of
//! the wrapped program, and `backend-sim` and `backend-back-sim` of its
//! compiled code (the placement). A lifted program with two result words
//! swapped, or a move to the wrong data word, is refuted.

use crate::support::edit::edited;
use crate::support::locals_ir;
use crate::support::locals_ir::{
    AT, PATHS, QR, last_copy_wins, names_twice, near_misses, ordinary_misses, root,
};
#[path = "../../../recant-lift/tests/support/locals_mutants.rs"]
mod locals_mutants;
use crate::support::{demangled, ir, prove, z3};
use locals_mutants::line_mutants;
use recant_lift::Lifted;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::{self, Func, Term};
use recant_smt::{lift_mem, lift_struct, sim_lift};
use recant_syntax::ast::{ExprKind, StmtKind};
use recant_syntax::check::MAIN;
use std::path::Path;

/// The IR of the crate of `path`.
fn ir_of(path: &str) -> &'static str {
    static W: recant_meter::Once<String> = recant_meter::Once::new();
    match path.split("::").next().unwrap_or_default() {
        "kernels" => ir::ir_host(),
        "arrays" => crate::support::arrays_ir(),
        _ => W.get_or_init(|| {
            let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("smt-workloads-chacha-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("tmpdir");
            let src = dir.join("lib.rs");
            std::fs::write(&src, root(env!("CARGO_MANIFEST_DIR"))).expect("the root");
            let text = ir::compile_crate_host(src.to_str().expect("utf8"), "workloads", 0);
            std::fs::remove_dir_all(&dir).ok();
            text
        }),
    }
}

/// The symbol of `path` in `text`.
fn symbol(text: &str, path: &str) -> String {
    llvm_ir::defines(text)
        .into_iter()
        .find(|s| demangled(s) == path && s.contains(AT))
        .unwrap_or_else(|| panic!("no symbol for {path}"))
}

/// The checker's reading and the lifted program of `path`.
fn both(path: &str) -> (Func, Lifted) {
    let text = ir_of(path);
    let sym = symbol(text, path);
    let f = llvm_ir::read(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    let l = recant_lift::lift(text, &sym).unwrap_or_else(|e| panic!("{path}: {e}"));
    (f, l)
}

/// Every certificate of `l`: the scalar program's, the moves', the wrapped
/// program's against its source, and the compiled code's.
fn certificates(f: &Func, l: &Lifted, what: &str) -> Vec<Certificate> {
    let c = l.checked().expect("checked");
    let mut v = vec![
        lift_struct::certificate(f, l, what).unwrap_or_else(|e| panic!("{e}")),
        sim_lift::lift(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}")),
        cert_lift::lift(f, &c, &Io::of(l), what).unwrap_or_else(|e| panic!("{what}: {e}")),
        lift_mem::wrapper(f, l, what).unwrap_or_else(|e| panic!("{what}: {e}")),
    ];
    let w = l.memory.as_ref().expect("the data memory");
    let t = recant_syntax::lower::lower(&w.program).expect("core terms");
    let wc = recant_mir::wf::check(&w.module).expect("checked");
    for (name, target) in crate::support::targets(&wc) {
        let what = format!("{what} wrapped {name}");
        v.push(
            recant_smt::sim_lower::lower_sim(&t, &wc, target, &what)
                .unwrap_or_else(|e| panic!("{what}: {e}")),
        );
    }
    let p = recant_backend::compile_mem(&wc, w.msize()).expect("compiles");
    v.push(
        recant_smt::sim_backend::backend(&wc, &p, what).unwrap_or_else(|e| panic!("{what}: {e}")),
    );
    let back = format!("{what} back");
    v.push(
        recant_smt::sim_backend::backend_back(&wc, &p, &back)
            .unwrap_or_else(|e| panic!("{what}: {e}")),
    );
    v
}

/// The checker reads each copy, with the same parameters, result words
/// and arrays as the lifter's; its certificates are built (no solver).
#[test]
fn the_checker_reads_each_copy_and_builds_its_certificates() {
    for path in PATHS {
        let (f, l) = both(path);
        let m = f.memory.as_ref().expect("arrays");
        let names: Vec<&str> = m.arrays.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(&names[..2], &["key", "nonce"], "{path}");
        assert_eq!(
            (f.rets.len(), m.msize, f.params.len()),
            (16, 15, 16),
            "{path}"
        );
        assert!(
            f.blocks.iter().all(|b| b.insts.is_empty()),
            "{path}: moves only"
        );
        let lm = &l.memory.as_ref().expect("arrays").memory;
        assert_eq!(lm.msize(), m.msize, "{path}");
        assert_eq!(certificates(&f, &l, path).len(), 7, "{path}");
    }
}

/// Each near miss of each copy is refused by the checker's reading, by
/// name (the twin of recant-lift's `tests/locals.rs`).
fn check_local_near_misses(paths: &[&str]) {
    for path in paths {
        let text = ir_of(path);
        let sym = symbol(text, path);
        let wrong: Vec<String> = near_misses(text)
            .iter()
            .filter_map(|nm| match llvm_ir::read(&nm.ir, &sym) {
                Ok(_) => Some(format!("{path}, {}: read", nm.what)),
                Err(e) if !e.contains(&nm.checker) => Some(format!("{path}, {}: {e}", nm.what)),
                Err(_) => None,
            })
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_local_arrays_and_copies_are_refused_by_the_checker() {
    let _budget = recant_meter_budgets::budget!();
    check_local_near_misses(&PATHS);
}

/// Tier 1 representative: `arrays` and `kernels` copies (skips recompiling `workloads`).
#[test]
fn near_misses_of_local_arrays_sample_is_refused_by_the_checker() {
    check_local_near_misses(&PATHS[..2]);
}

/// The last copy into a word wins (#503's review; the twin of
/// recant-lift's `the_last_copy_into_a_word_wins`): in each copy, the
/// checker reads `last_copy_wins`, and its result words 0 to 3 are the
/// operands of words 4 to 7 (the key's words 0 to 3), not the constants.
#[test]
fn the_last_copy_into_a_word_wins_in_the_checkers_reading() {
    for path in PATHS {
        let text = last_copy_wins(ir_of(path));
        let f =
            llvm_ir::read(&text, &symbol(&text, path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        let rets = f
            .blocks
            .iter()
            .find_map(|b| match &b.term {
                Term::Ret(v) => Some(v.clone()),
                _ => None,
            })
            .expect("a return");
        assert_eq!(rets.len(), 16, "{path}");
        assert_eq!(rets[..4], rets[4..8], "{path}");
        assert!(rets[..4].iter().all(|r| !rets[8..].contains(r)), "{path}");
    }
}

/// A name defined twice (here a parameter's, `%key`, given to the return
/// slot's pointer too) is refused by the checker, whatever the function
/// holds (LLVM's parser refuses such IR too): since #566 by the gate's
/// name table, before the reading's own rule.
#[test]
fn a_name_defined_twice_is_refused_by_the_checker() {
    for path in PATHS {
        let text = ir_of(path);
        let counter = "store i32 %counter, ptr %s.sroa.6.0._0.sroa_idx";
        let named = edited(text, AT, "%s.sroa.6.0._0.sroa_idx = ", "%key = ");
        let ir = edited(&named, AT, counter, "store i32 %counter, ptr %key");
        match llvm_ir::read(&ir, &symbol(&ir, path)) {
            Ok(_) => panic!("{path}: read"),
            Err(e) => assert!(
                e.contains("a local name defined twice in the function: `%key`"),
                "{path}: {e}"
            ),
        }
    }
}

/// LLVM's one local namespace (#503's re-check): v17's entry label
/// `counter:` beside the parameter `%counter`, and `%_0.i15` defined a
/// second time, are refused as defined twice (since #566 by the gate's
/// name table, before the reading's own rule of one name, which stays for
/// the names the reading makes itself: a two-word group's); two
/// `byval(%T)` parameters are not (`%T` is a type name), whatever else
/// refuses them.
#[test]
fn one_name_is_defined_once_in_the_checkers_reading() {
    for path in PATHS {
        let text = ir_of(path);
        let [v17, again, byval] = names_twice(text);
        // `again` and `byval` change `quarter_round`, which the pass does not touch
        let qr = path.replace("initial_state", "quarter_round");
        let qr_sym = llvm_ir::defines(text)
            .into_iter()
            .find(|s| demangled(s) == qr && s.contains(QR))
            .unwrap_or_else(|| panic!("no symbol for {qr}"));
        let read = |ir: &str, sym: &str| llvm_ir::read(ir, sym);
        let refused = |r: Result<llvm_ir::Func, String>, want: &str| match r {
            Ok(_) => panic!("{path}: {want}: read"),
            Err(e) => assert!(e.contains(want), "{path}: {e}"),
        };
        refused(
            read(&v17, &symbol(&v17, path)),
            "a local name defined twice in the function: `%counter`",
        );
        refused(
            read(&again, &qr_sym),
            "a local name defined twice in the function: `%_0.i15`",
        );
        assert!(read(text, &qr_sym).is_ok(), "{qr} as rustc wrote it");
        if let Err(e) = read(&byval, &qr_sym) {
            assert!(!e.contains("defined twice"), "{path}: {e}");
        }
    }
}

/// Every certificate of each copy proves, and of `last_copy_wins` (the
/// arrays copy).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_local_array_kernels_are_certified() {
    let z3 = z3();
    let wins = last_copy_wins(ir_of(PATHS[2]));
    let sym = symbol(&wins, PATHS[2]);
    let f = llvm_ir::read(&wins, &sym).unwrap_or_else(|e| panic!("last copy wins: {e}"));
    let l = recant_lift::lift(&wins, &sym).unwrap_or_else(|e| panic!("last copy wins: {e}"));
    for c in certificates(&f, &l, "last copy wins") {
        let v = prove(&z3, &c).unwrap_or_else(|e| panic!("last copy wins: {e}"));
        println!(
            "last copy wins {:?} {}: {:?}, rlimit {}",
            c.claim, c.name, v.outcome, v.rlimit
        );
        assert!(
            matches!(v.outcome, Outcome::Proved),
            "last copy wins {:?}: {:?}",
            c.claim,
            v.outcome
        );
    }
    for path in PATHS {
        let (f, l) = both(path);
        for c in certificates(&f, &l, path) {
            let v = prove(&z3, &c).unwrap_or_else(|e| panic!("{path}: {e}"));
            println!(
                "{path} {:?} {}: {:?}, rlimit {}",
                c.claim, c.name, v.outcome, v.rlimit
            );
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "{path} {:?} {}: {:?}",
                c.claim,
                c.name,
                v.outcome
            );
        }
    }
}

/// The lifted program with the first two key words' outputs swapped is
/// refuted by `lift` (whole run) and `lift-sim`; a load of the key's first
/// word moved to the nonce's is refuted by `lift-mem`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_moves_are_refuted() {
    let z3 = z3();
    let (f, l) = both("arrays::chacha20::initial_state");
    let mut swapped = l.clone();
    swapped.outputs.swap(4, 5);
    let c = swapped.checked().expect("checked");
    for cert in [
        cert_lift::lift(&f, &c, &Io::of(&swapped), "swapped").expect("built"),
        sim_lift::lift(&f, &swapped, "swapped").expect("built"),
    ] {
        let v = prove(&z3, &cert).expect("ran");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{:?}: {:?}",
            cert.claim,
            v.outcome
        );
    }
    let mut moved = l.clone();
    let w = moved.memory.as_mut().expect("arrays");
    let load_len = w.memory.words.len();
    let p = w
        .program
        .procs
        .iter_mut()
        .find(|p| p.name.text == MAIN)
        .expect("main");
    for s in &mut p.body[..load_len] {
        if let StmtKind::Mem { e, .. } = &mut s.kind
            && let ExprKind::Lit(a) = &mut e.kind
            && *a == 0
        {
            *a = 8;
        }
    }
    w.module = recant_mir::lower::lower(&w.program).expect("lowers");
    let cert = lift_mem::wrapper(&f, &moved, "moved").expect("built");
    let v = prove(&z3, &cert).expect("ran");
    assert!(
        matches!(v.outcome, Outcome::Refuted(_)),
        "lift-mem: {:?}",
        v.outcome
    );
}

/// #503's second re-check: a metadata attachment, then a second
/// instruction, on an ordinary line (a `load`, an `add`, a `store`, a
/// `br`) is refused by the checker's reading (`llvm_tail`); the twin of
/// recant-lift's test. Each function reads as rustc wrote it.
#[test]
fn a_second_instruction_after_an_attachment_is_refused_by_the_checker() {
    let arrays = crate::support::arrays_ir();
    let kernels = ir::ir_host();
    for (path, at, ir) in ordinary_misses(arrays, kernels) {
        let text = if path.starts_with("arrays") {
            arrays
        } else {
            kernels
        };
        let sym = llvm_ir::defines(text)
            .into_iter()
            .find(|s| demangled(s) == path && s.contains(at))
            .unwrap_or_else(|| panic!("no symbol for {path}"));
        assert!(
            llvm_ir::read(text, &sym).is_ok(),
            "{path} as rustc wrote it"
        );
        match llvm_ir::read(&ir, &sym) {
            Ok(_) => panic!("{path}: read"),
            Err(e) => assert!(
                e.contains("a module line of no allowed kind"),
                "{path}: {e}"
            ),
        }
    }
}

/// #503's fourth re-check, the gate's evidence on the checker: every line
/// of each real copy with a token more, its last token dropped, or its last
/// operand a constant expression is refused by the checker's reading, by
/// the gate's names; the twin of recant-lift's test.
fn check_local_line_mutants(paths: &[&str], step: usize) -> usize {
    let mut n = 0;
    for path in paths {
        let text = ir_of(path);
        let sym = symbol(text, path);
        let mutants = line_mutants(text);
        let last = mutants.len().saturating_sub(1);
        for (i, (what, ir, why)) in mutants.into_iter().enumerate() {
            if step > 1 && i != 0 && i != last && i % step != 0 {
                continue;
            }
            match llvm_ir::read(&ir, &sym) {
                Ok(_) => panic!("{path}, {what}: read"),
                Err(e) => assert!(e.contains(why), "{path}, {what}: {e}"),
            }
            n += 1;
        }
    }
    n
}

#[test]
#[ignore = "tier2"]
fn tier2_every_real_line_changed_by_a_token_is_refused_by_the_checker() {
    let _budget = recant_meter_budgets::budget!();
    let n = check_local_line_mutants(&PATHS, 1);
    assert_eq!(n, 3 * 40, "3 copies, 15 lines: 15 + 15 + 10 operands");
}

/// Tier 1 representative: first, last, and every 10th line mutant on the `arrays` copy.
#[test]
fn real_line_changed_by_a_token_sample_is_refused_by_the_checker() {
    let n = check_local_line_mutants(&PATHS[..1], 10);
    assert!(n > 0);
}
