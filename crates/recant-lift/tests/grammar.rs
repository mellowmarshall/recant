//! The line grammar (#509) on the lifter's side: every line of a function
//! the lifter reads is one production of the gate (`recant_lift::gate`),
//! and the module lines it depends on too. The kernels fixture's IR with
//! one line changed (#509's probes and the module-line near misses,
//! `tests/support/grammar_ir.rs`, which recant-smt's twin reads too) is
//! refused by name, and every line of every function the lifter lifts,
//! changed by one token, is refused by the gate or reads as edited.

#[path = "support/edit.rs"]
mod edit;
#[path = "support/grammar_ir.rs"]
mod grammar_ir;
#[path = "support/ir.rs"]
mod ir;
#[path = "support/text_ir.rs"]
mod text_ir;

use grammar_ir::{Edit, GATE, OPTIONAL, line_mutants, near_misses, small, with_line};
use recant_lift::{Error, lift};

/// The symbol of the function whose `define` line holds `at`.
fn symbol(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// #509's probes, the module-line near misses and the module text's
/// (`tests/support/text_ir.rs`, #509's review): each refused by name; the
/// functions as rustc wrote them lift.
#[test]
fn near_misses_of_the_line_grammar_are_refused() {
    let ir = ir::ir();
    let misses = near_misses(ir);
    for at in [grammar_ir::AT, grammar_ir::QR, grammar_ir::POT] {
        let sym = symbol(ir, at);
        assert!(lift(ir, &sym).is_ok(), "{at} as rustc wrote it");
    }
    assert_eq!(misses.len(), 17);
    let text = text_ir::near_misses(ir);
    assert_eq!(text.len(), 26);
    for nm in misses.into_iter().chain(text) {
        let sym = symbol(ir, nm.at);
        match lift(&nm.ir, &sym) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e) => assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what),
        }
    }
}

/// Every line of the three functions the near misses change
/// (`initial_state`, `quarter_round`, `rounding_divide_by_pot`), with a
/// token appended, a token dropped, a value swapped for a constant
/// expression, or the next instruction on its line: refused by the gate,
/// or (a token dropped) a line of an allowed shape that reads as edited:
/// a flag or an attribute of the production's explicit set, which the
/// reader reads by token, or the entry block's label (LLVM then numbers
/// the block, and so does the lifter). A `define` line whose symbol is
/// changed names no function. Values of two types swapped give IR that
/// LLVM rejects (a name used at another type than its definition's); the
/// checker's twin reads those, and runs both readers on every function of
/// the fixture that both take.
#[test]
fn every_line_mutant_of_a_lift_is_refused_or_reads_as_edited() {
    let ir = ir::ir();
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
        for m in line_mutants(&module, at)
            .into_iter()
            .filter(|m| m.edit != Edit::Swap)
        {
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
