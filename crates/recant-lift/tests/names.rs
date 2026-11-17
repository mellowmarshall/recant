//! The name table (#566) on the lifter's side (`gate_names`): a local
//! name is defined once in its function and used only at the type of its
//! definition. The kernels fixture's IR with one line changed
//! (`tests/support/names_ir.rs`, which recant-smt's twin reads too) is
//! refused by name; real lines that use a name before its definition, and
//! real `define` lines whose attributes hold other type words, are read.

#[path = "support/edit.rs"]
mod edit;
#[path = "support/grammar_ir.rs"]
#[allow(dead_code)] // the line mutants serve grammar.rs
mod grammar_ir;
#[path = "support/ir.rs"]
mod ir;
#[path = "support/names_ir.rs"]
mod names_ir;
#[path = "support/phi_order_ir.rs"]
mod phi_order_ir;

use recant_lift::{lift, lift_with};

/// The symbol of the function whose `define` line holds `at`.
fn symbol(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// Each near miss: the function as rustc wrote it lifts; changed, it is
/// refused by the gate with the rule, the name and both types.
#[test]
fn a_name_at_another_type_twice_or_undefined_is_refused_by_name() {
    let ir = ir::ir_host();
    let misses = names_ir::near_misses(ir);
    assert_eq!(misses.len(), 9);
    for nm in misses {
        let sym = symbol(ir, nm.at);
        assert!(lift(ir, &sym).is_ok(), "{}: as rustc wrote it", nm.what);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => {
                assert!(
                    matches!(e, recant_lift::Error::Unsupported { .. }),
                    "{}: expected gate refusal, got {e:?}",
                    nm.what
                );
                assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what);
            }
        }
    }
}

/// A name used on a line before the line that defines it (a loop's
/// `phi`, a branch to a later block, a `phi` from a later block): the
/// function lifts.
#[test]
fn a_use_before_its_definition_in_line_order_is_read() {
    let ir = ir::ir_host();
    for (what, at, used, defined) in names_ir::LATER {
        let lines = names_ir::lines(ir, at);
        let find = |part: &str| lines.iter().position(|l| l.contains(part));
        let (u, d) = (find(used).expect(used), find(defined).expect(defined));
        assert!(u < d, "{what}: the use comes first");
        let sym = symbol(ir, at);
        assert!(lift(ir, &sym).is_ok(), "{what}: {:?}", lift(ir, &sym).err());
    }
}

/// `define` lines whose attributes hold other type words (`sret([16 x
/// i8])`, a parameter's `range(i64 ...)`, the result's `range(i32 ...)`
/// before the parameters): each parameter has its first token's type, and
/// the function lifts.
#[test]
fn a_parameter_has_the_type_of_its_first_token() {
    let ir = ir::ir_host();
    for (what, at, caps) in names_ir::DEFINES {
        let sym = symbol(ir, at);
        let got = lift_with(ir, &sym, caps);
        assert!(got.is_ok(), "{what}: {:?}", got.err());
    }
}

/// Each phi-entry and numbered-value-order near miss (#578) is refused by the
/// lifter at the gate, and each valid gap / duplicate-edge agreement lifts.
#[test]
fn phi_entries_and_numbered_order_rules_hold() {
    let (ir, ir_dbg) = (ir::ir_host(), ir::ir_host_dbg());
    let misses = phi_order_ir::near_misses(ir);
    assert_eq!(misses.len(), 21);
    let dbg_misses = phi_order_ir::near_misses_dbg(ir_dbg);
    assert_eq!(dbg_misses.len(), 4);
    for (base, nm) in misses
        .into_iter()
        .map(|m| (ir, m))
        .chain(dbg_misses.into_iter().map(|m| (ir_dbg, m)))
    {
        let sym = symbol(base, nm.at);
        assert!(lift(base, &sym).is_ok(), "{}: as rustc wrote it", nm.what);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => {
                assert!(
                    matches!(e, recant_lift::Error::Unsupported { .. }),
                    "{}: expected gate refusal, got {e:?}",
                    nm.what
                );
                let msg = e.to_string();
                assert!(msg.contains(nm.want), "{}: {msg}", nm.what);
                if nm.what.contains("first line") {
                    let ln = phi_order_ir::first_trailing_dbg_line(&nm.ir, nm.at);
                    assert!(msg.contains(&format!("line {ln}:")), "{}: {msg}", nm.what);
                }
            }
        }
    }
    for (label, (at, bad_ir, want)) in [
        ("implicit block ref", phi_order_ir::implicit_block_ref(ir)),
        (
            "after terminator",
            phi_order_ir::non_entry_after_terminator(ir),
        ),
    ] {
        let err = lift(&bad_ir, &symbol(ir, at)).unwrap_err().to_string();
        assert!(err.contains(want), "{label}: {err}");
    }
    let oks = phi_order_ir::agreements(ir);
    assert_eq!(oks.len(), 5);
    let dbg_oks = phi_order_ir::agreements_dbg(ir_dbg);
    assert_eq!(dbg_oks.len(), 1);
    for (base, ok) in oks
        .into_iter()
        .map(|m| (ir, m))
        .chain(dbg_oks.into_iter().map(|m| (ir_dbg, m)))
    {
        let sym = symbol(base, ok.at);
        let lifted = lift(&ok.ir, &sym).unwrap_or_else(|e| panic!("{}: {e:?}", ok.what));
        if ok.what.contains("slot 3") {
            assert_eq!(lifted.panics[0].block, "3", "{}", ok.what);
        }
    }
}
