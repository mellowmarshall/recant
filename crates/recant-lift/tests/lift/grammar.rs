//! The line grammar (#509) on the lifter's side: every line of a function
//! the lifter reads is one production of the gate (`recant_lift::gate`),
//! and the module lines it depends on too. The kernels fixture's IR with
//! one line changed (#509's probes and the module-line near misses,
//! `tests/support/grammar_ir.rs`, which recant-smt's twin reads too) is
//! refused by name, and every line of every function the lifter lifts,
//! changed by one token, is refused by the gate or reads as edited.

use crate::aimed_decl_ir;
use crate::aimed_ir;
use crate::aimed_meta_di_ir;
use crate::aimed_meta_ir;
use crate::aimed_meta_nodes_ir;
use crate::edit;
use crate::grammar_ir;
use crate::ir;
use crate::rules_ir;
use crate::text_ir;
use crate::token_ir;

use grammar_ir::{Edit, GATE, OPTIONAL, line_mutants, near_misses, small, with_line};
use recant_lift::{Error, lift};

/// Run `f` over `items` across available CPU cores (carrying `recant_meter`).
fn par_for_each<T: Sync>(items: &[T], f: impl Fn(&T) + Sync) {
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(items.len().max(1));
    if threads <= 1 {
        for item in items {
            f(item);
        }
        return;
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads {
            let next = &next;
            let f = &f;
            s.spawn(recant_meter::carry(move || {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    f(item);
                }
            }));
        }
    });
}

/// The symbol of the function whose `define` line holds `at`.
fn symbol(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// #509's probes, the module-line near misses, the module text's
/// (`tests/support/text_ir.rs`, #509's review) and the token boundaries'
/// (`tests/support/token_ir.rs`, #516): each refused by name; the
/// functions as rustc wrote them lift.
#[test]
fn near_misses_of_the_line_grammar_are_refused() {
    let ir = ir::ir_host();
    let misses = near_misses(ir);
    for at in [grammar_ir::AT, grammar_ir::QR, grammar_ir::POT] {
        let sym = symbol(ir, at);
        assert!(lift(ir, &sym).is_ok(), "{at} as rustc wrote it");
    }
    assert_eq!(misses.len(), 17);
    let text = text_ir::near_misses(ir);
    assert_eq!(text.len(), 41);
    let tokens = token_ir::near_misses(ir);
    assert_eq!(tokens.len(), 35);
    for nm in misses.into_iter().chain(text).chain(tokens) {
        let sym = symbol(ir, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    }
    for ok in text_ir::agreements(ir) {
        let sym = symbol(ir, ok.at);
        assert!(lift(&ok.ir, &sym).is_ok(), "{}", ok.what);
    }
}

/// Every line of the three functions the near misses change
/// (`initial_state`, `quarter_round`, `rounding_divide_by_pot`), with a
/// token appended, a token dropped, a value swapped for a constant
/// expression, two values of different types swapped, or the next
/// instruction on its line: refused by the gate, or (a token dropped) a
/// line of an allowed shape that reads as edited: a flag or an attribute
/// of the production's explicit set, which the reader reads by token, or
/// the entry block's label (LLVM then numbers the block, and so does the
/// lifter). A `define` line whose symbol is changed names no function.
/// Two values of different types swapped (IR that LLVM rejects) are
/// refused by the gate's name table (#566). The checker's twin runs both
/// readers on every function of the fixture that both take.
#[test]
fn every_line_mutant_of_a_lift_is_refused_or_reads_as_edited() {
    let ir = ir::ir_host();
    let (mut n, mut read) = (0, 0);
    let syms: Vec<String> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .map(|l| symbol(l, "define"))
        .filter(|s| {
            [grammar_ir::AT, grammar_ir::QR, grammar_ir::POT]
                .iter()
                .any(|at| s.contains(at))
        })
        .collect();
    assert_eq!(syms.len(), 3);
    for sym in &syms {
        let (module, at) = small(ir, sym);
        assert!(lift(&module, sym).is_ok(), "{sym} alone");
        for m in line_mutants(&module, at) {
            n += 1;
            let what = format!("{sym} {:?} `{}`", m.edit, m.text);
            match lift(&with_line(&module, m.line, &m.text), sym) {
                Err(Error::NoFunction(_)) => assert!(m.line == at, "{what}"),
                Err(e) if m.edit == Edit::Drop => assert!(!e.to_string().is_empty()),
                Err(e) => {
                    let e = e.to_string();
                    assert!(GATE.iter().any(|g| e.contains(g)), "{what}: {e}");
                }
                Ok(_) => {
                    read += 1;
                    let entry = m.line == at + 1 && m.dropped.ends_with(':');
                    let optional = OPTIONAL.contains(&m.dropped.as_str())
                        || (m.dropped.starts_with('#') && m.dropped[1..].parse::<u32>().is_ok());
                    assert!(
                        m.edit == Edit::Drop && (optional || entry),
                        "{what}: lifted"
                    );
                }
            }
        }
    }
    println!(
        "{} functions, {n} line mutants, {read} read as edited",
        syms.len()
    );
}

/// A `phi` whose incoming value and block are swapped (`[ %bb, %v ]`, IR
/// that LLVM rejects): the lifter refuses it by name, with no panic
/// (#516: the in-place walk indexed the blocks by `%v` and panicked,
/// `inplace.rs:296`). Since #566 the gate's name table refuses it first
/// (a label used as an `i32`); the walk's own refusal (`which names no
/// block`) stays behind it so that the walk never indexes by a name that
/// is no block.
#[test]
fn a_phi_from_a_value_is_refused_by_name() {
    let ir = ir::ir_host();
    let at = "7kernels11qr_rounds_a";
    let phi = "phi i32 [ %0, %bb5.preheader.new ], [ %_0.i13.i.1, %bb5 ]";
    let swapped = edit::edited(
        ir,
        at,
        phi,
        "phi i32 [ %bb5.preheader.new, %0 ], [ %_0.i13.i.1, %bb5 ]",
    );
    let sym = symbol(ir, at);
    assert!(lift(ir, &sym).is_ok(), "{at} as rustc wrote it");
    let e = lift(&swapped, &sym).expect_err("the swapped phi");
    let want = "a local name used at another type than its definition's: `%bb5.preheader.new` is `label`, used as `i32`";
    assert!(e.to_string().contains(want), "{e}");
}

/// The older rules behind the gate that #516 keeps, each reached by a
/// near miss that the gate takes (`tests/support/rules_ir.rs`): the slice
/// element-type rule, the slice rule that `forms::raw_by_value` and
/// `forms::opt_slice` fail (their own lines meet the gate first), and a
/// table string that holds `, align`, which the lifter now reads whole.
#[test]
fn older_rules_behind_the_gate_are_reached() {
    let ir = ir::ir_host();
    let misses = rules_ir::near_misses(ir);
    assert_eq!(misses.len(), 3);
    for m in misses {
        let sym = symbol(ir, m.at);
        match (m.want, recant_lift::lift_with(&m.ir, &sym, &m.caps)) {
            (None, Ok(_)) => {}
            (Some(w), Err(e)) => assert!(e.to_string().contains(w), "{}: {e}", m.what),
            (_, r) => panic!("{}: {:?}", m.what, r.map(|_| "lifted")),
        }
    }
}

/// #577's gate additions (non-empty `range`, defined panic-argument globals,
/// defined `#dbg_*` metadata, `DW_` allowlist): each near miss is refused by
/// name, and each agreement lifts.
#[test]
fn aimed_near_misses_of_the_gates_are_refused() {
    let ir = ir::ir_host();
    let dbg = ir::ir_host_dbg();
    let misses = aimed_ir::near_misses(ir);
    assert_eq!(misses.len(), 25);
    let misses_dbg = aimed_ir::near_misses_dbg(dbg);
    assert_eq!(misses_dbg.len(), 9);
    let (p_msg, p_loc, p_file) = aimed_ir::pot_panic_globals(ir);
    let tab = format!("@{}", grammar_ir::sigma(ir));
    let all: Vec<(&str, bool, _)> = misses
        .into_iter()
        .map(|m| (ir, false, m))
        .chain(misses_dbg.into_iter().map(|m| (dbg, true, m)))
        .collect();
    par_for_each(&all, |(src, is_dbg, nm)| {
        let sym = symbol(src, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => {
                let msg = e.to_string();
                assert!(msg.contains(nm.want), "{}: {msg}", nm.what);
                if *is_dbg {
                    let nth = usize::from(nm.what.contains("#dbg_declare"));
                    let line = aimed_ir::qr_dbg_line(&nm.ir, nth);
                    assert!(msg.contains(&format!("line {line}:")), "{}: {msg}", nm.what);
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
                    assert!(msg.contains(&format!("line {line}:")), "{}: {msg}", nm.what);
                }
            }
        }
    });
    let oks = aimed_ir::agreements(ir, dbg);
    assert_eq!(oks.len(), 5);
    let ok_pairs = [
        (ir, &oks[0]),
        (dbg, &oks[1]),
        (dbg, &oks[2]),
        (dbg, &oks[3]),
        (ir, &oks[4]),
    ];
    par_for_each(&ok_pairs, |(src, ok)| {
        let sym = symbol(src, ok.at);
        assert!(lift(&ok.ir, &sym).is_ok(), "{}", ok.what);
    });
}

#[test]
fn aimed_decl_and_attr_near_misses_are_refused() {
    let ir = ir::ir_host();
    let misses = aimed_decl_ir::near_misses(ir);
    assert_eq!(misses.len(), 35);
    par_for_each(&misses, |nm| {
        let sym = symbol(ir, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    });
    let (ir32, misses32) = aimed_decl_ir::near_misses32();
    assert_eq!(misses32.len(), 4);
    par_for_each(&misses32, |nm| {
        let sym = symbol(ir32, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    });
    let oks = aimed_decl_ir::agreements(ir);
    assert_eq!(oks.len(), 4);
    par_for_each(&oks, |ok| {
        let sym = symbol(ir, ok.at);
        assert!(lift(&ok.ir, &sym).is_ok(), "{}", ok.what);
    });
}

#[test]
fn aimed_meta_near_misses_are_refused() {
    let ir = ir::ir_host();
    let dbg = ir::ir_host_dbg();
    let misses = aimed_meta_ir::near_misses(ir);
    assert_eq!(misses.len(), 46);
    par_for_each(&misses, |nm| {
        let sym = symbol(ir, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    });
    let misses_dbg = aimed_meta_di_ir::near_misses_dbg(dbg);
    assert_eq!(misses_dbg.len(), 29);
    par_for_each(&misses_dbg, |nm| {
        let sym = symbol(dbg, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    });
    let oks = aimed_meta_ir::agreements(ir);
    par_for_each(&oks, |ok| {
        let sym = symbol(ir, ok.at);
        assert!(lift(&ok.ir, &sym).is_ok(), "{}", ok.what);
    });
}

#[test]
fn aimed_meta_near_misses_are_refused_nodes() {
    let ir = ir::ir_host();
    let dbg = ir::ir_host_dbg();
    let misses_nodes = aimed_meta_nodes_ir::near_misses(ir);
    assert_eq!(misses_nodes.len(), 33);
    par_for_each(&misses_nodes, |nm| {
        let sym = symbol(ir, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    });
    let misses_nodes_dbg = aimed_meta_nodes_ir::near_misses_dbg(dbg);
    assert_eq!(misses_nodes_dbg.len(), 129);
    par_for_each(&misses_nodes_dbg, |nm| {
        let sym = symbol(dbg, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    });
    let oks: Vec<_> = aimed_meta_di_ir::agreements_dbg(dbg)
        .into_iter()
        .chain(aimed_meta_nodes_ir::agreements_dbg(dbg))
        .collect();
    par_for_each(&oks, |ok| {
        let sym = symbol(dbg, ok.at);
        assert!(lift(&ok.ir, &sym).is_ok(), "{}", ok.what);
    });
}

#[test]
fn call_modifiers_require_call_on_the_same_line() {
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
        match recant_lift::gate(&bad) {
            Ok(_) => panic!("{what}: gate accepted"),
            Err((_, e)) => assert!(e.contains(want), "{what}: {e}"),
        }
        match lift(&bad, &sym) {
            Ok(_) => panic!("{what}: lifted"),
            Err(e) => assert!(e.to_string().contains(want), "{what}: {e}"),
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
            recant_lift::gate(&ok_ir).is_ok(),
            "{ok_mod} call refused by text gate"
        );
    }
}
