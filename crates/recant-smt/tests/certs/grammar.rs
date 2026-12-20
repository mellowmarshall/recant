//! The line grammar (#509) on the trusted side: every line of a function
//! the checker reads is one production of its gate (`llvm_gate`, written
//! apart from the lifter's), and the module lines it depends on too. The
//! kernels fixture's IR with one line changed (#509's probes and the
//! module-line near misses, `tests/support/grammar_ir.rs`) is refused by
//! name, and every line of every function both readers take, changed by
//! one token, is refused by both gates or read alike by both readers.

#[path = "../../../recant-lift/tests/support/aimed_decl_ir.rs"]
mod aimed_decl_ir;
#[path = "../../../recant-lift/tests/support/aimed_ir.rs"]
mod aimed_ir;
#[path = "../../../recant-lift/tests/support/aimed_meta_di_ir.rs"]
mod aimed_meta_di_ir;
#[path = "../../../recant-lift/tests/support/aimed_meta_ir.rs"]
mod aimed_meta_ir;
#[path = "../../../recant-lift/tests/support/aimed_meta_nodes_ir.rs"]
mod aimed_meta_nodes_ir;
#[path = "../../../recant-lift/tests/support/grammar_ir.rs"]
pub(super) mod grammar_ir;
#[path = "../../../recant-lift/tests/support/rules_ir.rs"]
mod rules_ir;
#[path = "../../../recant-lift/tests/support/text_ir.rs"]
mod text_ir;
#[path = "../../../recant-lift/tests/support/token_ir.rs"]
mod token_ir;

use crate::support::{edit, ir};
use grammar_ir::{AT, Edit, GATE, OPTIONAL, POT, QR, line_mutants, near_misses, small, with_line};
use recant_smt::llvm_ir;

/// The symbol of the function whose `define` line holds `at`.
pub(super) fn symbol(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// #509's probes, the module-line near misses, the module text's (#509's
/// review) and the token boundaries' (#516): each refused by the checker
/// by name; the functions as rustc wrote them read.
#[test]
fn near_misses_of_the_line_grammar_are_refused_by_the_checker() {
    let ir = ir::ir_host();
    for at in [AT, QR, POT] {
        let sym = symbol(ir, at);
        assert!(llvm_ir::read(ir, &sym).is_ok(), "{at} as rustc wrote it");
    }
    let misses = near_misses(ir);
    assert_eq!(misses.len(), 17);
    let text = text_ir::near_misses(ir);
    assert_eq!(text.len(), 41);
    let tokens = token_ir::near_misses(ir);
    assert_eq!(tokens.len(), 35);
    for nm in misses.into_iter().chain(text).chain(tokens) {
        let sym = symbol(ir, nm.at);
        match llvm_ir::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    }
    for ok in text_ir::agreements(ir) {
        let sym = symbol(ir, ok.at);
        assert!(llvm_ir::read(&ok.ir, &sym).is_ok(), "{}", ok.what);
    }
}

/// Every line of every function of the kernels fixture that both readers
/// take, changed by one token (`grammar_ir::line_mutants`): with a token
/// appended, a value swapped for a constant expression, or the next
/// instruction on its line, both readers refuse it at the gate (or find no
/// function, its symbol changed); with a token dropped, both refuse it, or
/// both read it (a flag or an attribute of the production's explicit set,
/// read by token, or the entry block's label: LLVM numbers the block, and
/// so do both readers, #581);
/// with two values of different types swapped (IR LLVM rejects: a name at
/// another type than its definition's), both refuse it at the gate's name
/// table (#566).
fn check_line_mutants(ir: &str, syms: &[String]) {
    let counts = recant_smt::cert_par::each(syms, |sym| {
        let (mut n, mut read, mut swapped) = (0usize, 0usize, 0usize);
        let (module, at) = small(ir, sym);
        for m in line_mutants(&module, at) {
            n += 1;
            let text = with_line(&module, m.line, &m.text);
            let what = format!("{sym} {:?} `{}`", m.edit, m.text);
            let checker = llvm_ir::read(&text, sym).map(|_| ());
            swapped += usize::from(m.edit == Edit::Swap);
            let lifter = recant_lift::lift(&text, sym).map(|_| ());
            match (&lifter, &checker) {
                (Err(_), Err(e)) if m.line == at && e.starts_with("no function") => {}
                (Err(_), Err(_)) if m.edit == Edit::Drop => {}
                (Err(l), Err(e)) => {
                    let gated = |s: &str| GATE.iter().any(|g| s.contains(g));
                    assert!(gated(&l.to_string()) && gated(e), "{what}: {l} / {e}");
                }
                (Ok(()), Ok(())) => {
                    read += 1;
                    let entry = m.line == at + 1 && m.dropped.ends_with(':');
                    let optional = OPTIONAL.contains(&m.dropped.as_str())
                        || (m.dropped.starts_with('#') && m.dropped[1..].parse::<u32>().is_ok());
                    assert!(m.edit == Edit::Drop && (optional || entry), "{what}: read");
                }
                (Ok(()), Err(e)) => panic!("{what}: the lifter only ({e})"),
                (Err(l), Ok(())) => panic!("{what}: the checker only ({l})"),
            }
        }
        (n, read, swapped)
    });
    let (n, read, swapped) = counts
        .into_iter()
        .fold((0, 0, 0), |(a, b, c), (x, y, z)| (a + x, b + y, c + z));
    println!(
        "{} functions, {n} line mutants ({swapped} swaps), {read} read alike as edited",
        syms.len()
    );
}

#[test]
#[ignore = "tier2"]
fn tier2_every_line_mutant_is_refused_by_both_gates_or_read_alike() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir::ir_host();
    let lift_gated = recant_lift::gate(ir).expect("gate");
    let smt_gated = llvm_ir::gate(ir).expect("gate");
    let syms: Vec<String> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .map(|l| symbol(l, "define"))
        .filter(|s| {
            recant_lift::lift_gated(&lift_gated, s).is_ok()
                && llvm_ir::read_gated(&smt_gated, s).is_ok()
        })
        .collect();
    assert!(syms.len() >= 30, "{} taken", syms.len());
    check_line_mutants(ir, &syms);
}

/// Tier 1 representative: first, last, and every 10th `define` symbol that lifts and reads.
#[test]
fn line_mutants_sample_is_refused_by_both_gates_or_read_alike() {
    let ir = ir::ir_host();
    let lift_gated = recant_lift::gate(ir).expect("gate");
    let smt_gated = llvm_ir::gate(ir).expect("gate");
    let all_syms: Vec<String> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .map(|l| symbol(l, "define"))
        .collect();
    let last = all_syms.len().saturating_sub(1);
    let syms: Vec<String> = all_syms
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i == last || *i % 10 == 0)
        .map(|(_, s)| s)
        .filter(|s| {
            recant_lift::lift_gated(&lift_gated, s).is_ok()
                && llvm_ir::read_gated(&smt_gated, s).is_ok()
        })
        .collect();
    assert!(!syms.is_empty());
    check_line_mutants(ir, &syms);
}

/// The older rules behind the gate that #516 keeps, on the checker: each
/// reached by a near miss that the gate takes (`rules_ir`): the slice
/// element-type rule, the slice rule `forms::raw_by_value` and
/// `forms::opt_slice` fail, and a table string that holds `, align`, read
/// whole (the lifter now cuts it at the last `, align` too).
#[test]
fn older_rules_behind_the_gate_are_reached_by_the_checker() {
    let ir = ir::ir_host();
    let misses = rules_ir::near_misses(ir);
    assert_eq!(misses.len(), 3);
    for m in misses {
        let sym = symbol(ir, m.at);
        match (m.want, llvm_ir::read_with(&m.ir, &sym, &m.caps)) {
            (None, Ok(_)) => {}
            (Some(w), Err(e)) => assert!(e.contains(w), "{}: {e}", m.what),
            (_, r) => panic!("{}: {:?}", m.what, r.map(|_| "read")),
        }
    }
}

/// #577's gate additions on the checker side: each near miss is refused by
/// name, and each agreement reads.
#[test]
fn aimed_near_misses_of_the_gates_are_refused_by_the_checker() {
    let ir = ir::ir_host();
    let dbg = ir::ir_host_dbg();
    let misses = aimed_ir::near_misses(ir);
    assert_eq!(misses.len(), 25);
    let misses_dbg = aimed_ir::near_misses_dbg(dbg);
    assert_eq!(misses_dbg.len(), 9);
    let (p_msg, p_loc, p_file) = aimed_ir::pot_panic_globals(ir);
    let tab = format!("@{}", grammar_ir::sigma(ir));
    for (src, is_dbg, nm) in misses
        .into_iter()
        .map(|m| (ir, false, m))
        .chain(misses_dbg.into_iter().map(|m| (dbg, true, m)))
    {
        let sym = symbol(src, nm.at);
        match llvm_ir::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => {
                assert!(e.contains(nm.want), "{}: {e}", nm.what);
                if is_dbg {
                    let nth = usize::from(nm.what.contains("#dbg_declare"));
                    let line = aimed_ir::qr_dbg_line(&nm.ir, nth);
                    assert!(e.contains(&format!("line {line}:")), "{}: {e}", nm.what);
                } else if nm.what.ends_with("(#584)") {
                    let g = if nm.what.contains("message global") {
                        &p_msg
                    } else if nm.what.contains("inner file global") {
                        &p_file
                    } else if nm.what.starts_with("table:") {
                        &tab
                    } else {
                        &p_loc
                    };
                    let line = aimed_ir::global_def_line(&nm.ir, g);
                    assert!(e.contains(&format!("line {line}:")), "{}: {e}", nm.what);
                }
            }
        }
    }
    let oks = aimed_ir::agreements(ir, dbg);
    assert_eq!(oks.len(), 5);
    for (src, ok) in [
        (ir, &oks[0]),
        (dbg, &oks[1]),
        (dbg, &oks[2]),
        (dbg, &oks[3]),
        (ir, &oks[4]),
    ] {
        let sym = symbol(src, ok.at);
        assert!(llvm_ir::read(&ok.ir, &sym).is_ok(), "{}", ok.what);
    }
}

#[test]
fn aimed_decl_and_attr_near_misses_are_refused_by_the_checker() {
    let ir = ir::ir_host();
    let misses = aimed_decl_ir::near_misses(ir);
    assert_eq!(misses.len(), 35);
    for nm in misses {
        let sym = symbol(ir, nm.at);
        match llvm_ir::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    }
    let (ir32, misses32) = aimed_decl_ir::near_misses32();
    assert_eq!(misses32.len(), 4);
    for nm in misses32 {
        let sym = symbol(ir32, nm.at);
        match llvm_ir::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    }
    let oks = aimed_decl_ir::agreements(ir);
    assert_eq!(oks.len(), 4);
    for ok in oks {
        let sym = symbol(ir, ok.at);
        assert!(llvm_ir::read(&ok.ir, &sym).is_ok(), "{}", ok.what);
    }
}

#[test]
fn aimed_meta_near_misses_are_refused_by_the_checker() {
    let ir = ir::ir_host();
    let dbg = ir::ir_host_dbg();
    let misses = aimed_meta_ir::near_misses(ir);
    assert_eq!(misses.len(), 46);
    for nm in misses {
        let sym = symbol(ir, nm.at);
        match llvm_ir::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    }
    let misses_dbg = aimed_meta_di_ir::near_misses_dbg(dbg);
    assert_eq!(misses_dbg.len(), 29);
    for nm in misses_dbg {
        let sym = symbol(dbg, nm.at);
        match llvm_ir::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    }
    for ok in aimed_meta_ir::agreements(ir) {
        let sym = symbol(ir, ok.at);
        assert!(llvm_ir::read(&ok.ir, &sym).is_ok(), "{}", ok.what);
    }
}

#[test]
fn aimed_meta_near_misses_are_refused_nodes_by_the_checker() {
    let ir = ir::ir_host();
    let dbg = ir::ir_host_dbg();
    let misses_nodes = aimed_meta_nodes_ir::near_misses(ir);
    assert_eq!(misses_nodes.len(), 33);
    recant_smt::cert_par::each(&misses_nodes, |nm| {
        let sym = symbol(ir, nm.at);
        match llvm_ir::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    });
    let misses_nodes_dbg = aimed_meta_nodes_ir::near_misses_dbg(dbg);
    assert_eq!(misses_nodes_dbg.len(), 129);
    recant_smt::cert_par::each(&misses_nodes_dbg, |nm| {
        let sym = symbol(dbg, nm.at);
        match llvm_ir::read(&nm.ir, &sym) {
            Ok(_) => panic!("{}: read", nm.what),
            Err(e) => assert!(e.contains(nm.want), "{}: {e}", nm.what),
        }
    });
    let oks: Vec<_> = aimed_meta_di_ir::agreements_dbg(dbg)
        .into_iter()
        .chain(aimed_meta_nodes_ir::agreements_dbg(dbg))
        .collect();
    recant_smt::cert_par::each(&oks, |ok| {
        let sym = symbol(dbg, ok.at);
        assert!(llvm_ir::read(&ok.ir, &sym).is_ok(), "{}", ok.what);
    });
}

#[test]
fn call_modifiers_require_call_on_the_same_line_by_the_checker() {
    let ir = ir::ir_host();
    let sym = symbol(ir, grammar_ir::QR);
    let anchor = "  %_0.i18 = tail call noundef i32 @llvm.fshl.i32(i32 %_13, i32 %_13, i32 8)";
    let want = "a call modifier without `call` on the same line";
    for (what, repl) in [
        (
            "split tail",
            "  %_0.i18 = tail\n  call noundef i32 @llvm.fshl.i32(i32 %_13, i32 %_13, i32 8)",
        ),
        (
            "bare tail",
            "  tail\n  call noundef i32 @llvm.fshl.i32(i32 %_13, i32 %_13, i32 8)",
        ),
        (
            "bare musttail",
            "  musttail\n  call noundef i32 @llvm.fshl.i32(i32 %_13, i32 %_13, i32 8)",
        ),
        (
            "bare notail",
            "  notail\n  call noundef i32 @llvm.fshl.i32(i32 %_13, i32 %_13, i32 8)",
        ),
        (
            "double tail",
            "  %_0.i18 = tail tail call noundef i32 @llvm.fshl.i32(i32 %_13, i32 %_13, i32 8)",
        ),
        ("tail add", "  %_0.i18 = tail add i32 %_13, 8"),
    ] {
        let bad = edit::edited(ir, grammar_ir::QR, anchor, repl);
        match llvm_ir::gate(&bad) {
            Ok(_) => panic!("{what}: gate accepted"),
            Err(e) => assert!(e.contains(want), "{what}: {e}"),
        }
        match llvm_ir::read(&bad, &sym) {
            Ok(_) => panic!("{what}: read"),
            Err(e) => assert!(e.contains(want), "{what}: {e}"),
        }
    }
    for ok_mod in ["tail", "musttail", "notail"] {
        let ok_ir = edit::edited(
            ir,
            grammar_ir::QR,
            anchor,
            &format!(
                "  %_0.i18 = {ok_mod} call noundef i32 @llvm.fshl.i32(i32 %_13, i32 %_13, i32 8)"
            ),
        );
        assert!(
            llvm_ir::gate(&ok_ir).is_ok(),
            "{ok_mod} call refused by text gate"
        );
    }
}
