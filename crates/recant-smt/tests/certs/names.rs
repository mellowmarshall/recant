//! The name table (#566) on the trusted side (`llvm_gate_names`, written
//! apart from the lifter's): a local name is defined once in its function
//! and used only at the type of its definition. The kernels fixture's IR
//! with one line changed (`tests/support/names_ir.rs`) is refused by name
//! by the checker; real lines that use a name before its definition, and
//! real `define` lines whose attributes hold other type words, are read.

#[path = "../../../recant-lift/tests/support/names_ir.rs"]
mod names_ir;
#[path = "../../../recant-lift/tests/support/phi_order_ir.rs"]
mod phi_order_ir;

// `names_ir` reads `edit` and `grammar_ir` through `super::`
use crate::grammar::{grammar_ir, symbol};
use crate::support::{edit, ir};
use crate::target32::target32_ir::KERNELS32;
use recant_smt::lift_struct;
use recant_smt::llvm_ir;

fn targets() -> [(&'static str, &'static str); 2] {
    [("x86_64", ir::ir_host()), ("rv32im", KERNELS32)]
}

/// Each near miss: the checker reads the function as rustc wrote it, and
/// refuses it changed, at the gate, by the rule, the name and both types.
#[test]
fn a_name_at_another_type_twice_or_undefined_is_refused_by_the_checker() {
    for (tag, ir_text) in targets() {
        let misses = names_ir::near_misses(ir_text);
        assert_eq!(misses.len(), 9, "{tag}");
        for nm in misses {
            let sym = symbol(ir_text, nm.at);
            assert!(
                llvm_ir::read(ir_text, &sym).is_ok(),
                "{tag} {}: as rustc wrote it",
                nm.what
            );
            match llvm_ir::read(&nm.ir, &sym) {
                Ok(_) => panic!("{tag} {}: read", nm.what),
                Err(e) => assert!(e.contains(nm.want), "{tag} {}: {e}", nm.what),
            }
        }
    }
}

/// #566's finding on main: `crc32_step` with its `select`'s condition
/// swapped for the `i32` `%0` was read by both readers and lifted (the
/// condition a whole word), and the structural check passed the lift with
/// a certificate byte for byte the original's (`lift-sim` and `lift`
/// refused to build). Now both gates refuse that text, so no lift of it
/// and no certificate exist; the text as rustc wrote it still reads,
/// lifts and passes the structural check.
#[test]
fn the_ill_typed_select_of_crc32_step_has_no_lift_and_no_certificate() {
    for (tag, ir_text) in targets() {
        let nm = names_ir::near_misses(ir_text).remove(0);
        assert!(nm.what.contains("finding"), "{tag}: {}", nm.what);
        let sym = symbol(ir_text, nm.at);
        let f = llvm_ir::read(ir_text, &sym).expect("rustc's text reads");
        let l = recant_lift::lift(ir_text, &sym).expect("rustc's text lifts");
        assert!(
            lift_struct::check(&f, &l).is_ok(),
            "{tag}: rustc's text passes"
        );
        let e = llvm_ir::read(&nm.ir, &sym).expect_err("the checker refuses");
        assert!(e.contains(nm.want), "{tag}: {e}");
        let e = recant_lift::lift(&nm.ir, &sym).expect_err("the lifter refuses");
        assert!(e.to_string().contains(nm.want), "{tag}: {e}");
    }
}

/// A name used on a line before the line that defines it: the checker
/// reads the function.
#[test]
fn a_use_before_its_definition_in_line_order_is_read_by_the_checker() {
    for (tag, ir_text) in targets() {
        let later = if tag == "x86_64" {
            &names_ir::LATER[..]
        } else {
            &names_ir::LATER[1..]
        };
        for (what, at, used, defined) in later {
            let lines = names_ir::lines(ir_text, at);
            let find = |part: &str| lines.iter().position(|l| l.contains(part));
            let (u, d) = (find(used).expect(used), find(defined).expect(defined));
            assert!(u < d, "{tag} {what}: the use comes first");
            let got = llvm_ir::read(ir_text, &symbol(ir_text, at));
            assert!(got.is_ok(), "{tag} {what}: {:?}", got.err());
        }
    }
}

/// `define` lines whose attributes hold other type words: the checker
/// reads each function.
#[test]
fn a_parameter_has_the_type_of_its_first_word() {
    for (tag, ir_text) in targets() {
        for (what, at, caps) in names_ir::DEFINES {
            let label = if tag == "rv32im" && at == "5crc328checksum(" {
                "an `i32` parameter with `range(i32 0, ...)`"
            } else {
                what
            };
            let got = llvm_ir::read_with(ir_text, &symbol(ir_text, at), caps);
            assert!(got.is_ok(), "{tag} {label}: {:?}", got.err());
        }
    }
}

/// Each phi-entry and numbered-value-order near miss (#578) is refused by the
/// checker at the gate, and each valid gap / duplicate-edge agreement reads and
/// passes the structural check.
#[test]
fn phi_entries_and_numbered_order_rules_hold_on_the_checker() {
    for (tag, ir_text) in targets() {
        let misses = phi_order_ir::near_misses(ir_text);
        assert_eq!(misses.len(), 21, "{tag}");
        let mut cases = misses.into_iter().map(|m| (ir_text, m)).collect::<Vec<_>>();
        if tag == "x86_64" {
            let dbg_misses = phi_order_ir::near_misses_dbg(ir::ir_host_dbg());
            assert_eq!(dbg_misses.len(), 4);
            cases.extend(dbg_misses.into_iter().map(|m| (ir::ir_host_dbg(), m)));
        }
        for (base, nm) in cases {
            let sym = symbol(base, nm.at);
            assert!(
                llvm_ir::read(base, &sym).is_ok(),
                "{tag} {}: as rustc wrote it",
                nm.what
            );
            match llvm_ir::read(&nm.ir, &sym) {
                Ok(_) => panic!("{tag} {}: read", nm.what),
                Err(e) => {
                    assert!(e.contains(nm.want), "{tag} {}: {e}", nm.what);
                    if nm.what.contains("first line") {
                        let ln = phi_order_ir::first_trailing_dbg_line(&nm.ir, nm.at);
                        assert!(e.contains(&format!("line {ln}:")), "{tag} {}: {e}", nm.what);
                    }
                }
            }
        }
        for (label, (at, bad_ir, want)) in [
            (
                "implicit block ref",
                phi_order_ir::implicit_block_ref(ir_text),
            ),
            (
                "after terminator",
                phi_order_ir::non_entry_after_terminator(ir_text),
            ),
        ] {
            let err = llvm_ir::read(&bad_ir, &symbol(ir_text, at)).unwrap_err();
            assert!(err.contains(want), "{tag} {label}: {err}");
        }
        let oks = phi_order_ir::agreements(ir_text);
        assert_eq!(oks.len(), 5, "{tag}");
        let mut ok_cases = oks.into_iter().map(|m| (ir_text, m)).collect::<Vec<_>>();
        if tag == "x86_64" {
            let dbg_oks = phi_order_ir::agreements_dbg(ir::ir_host_dbg());
            assert_eq!(dbg_oks.len(), 1);
            ok_cases.extend(dbg_oks.into_iter().map(|m| (ir::ir_host_dbg(), m)));
        }
        for (base, ok) in ok_cases {
            let sym = symbol(base, ok.at);
            let f =
                llvm_ir::read(&ok.ir, &sym).unwrap_or_else(|e| panic!("{tag} {}: {e}", ok.what));
            let l = recant_lift::lift(&ok.ir, &sym)
                .unwrap_or_else(|e| panic!("{tag} {}: {e}", ok.what));
            assert!(lift_struct::check(&f, &l).is_ok(), "{tag} {}", ok.what);
        }
    }
}
