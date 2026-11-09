//! #427's mutant M6, pinned (#433): the case of a replaced step that runs
//! by the encoding ([`Replaced::Words`]) runs under its own condition and
//! the path's guard, not the path's guard alone. With the guard alone, the
//! words also run where the hook's other cases hold: the same claim while
//! the hook's guard is right, but no second line of defence where it is
//! wrong. Light: no solver, well under 0.1 s.

use super::{At, Hook, Replaced};
use crate::pisa::{Image, Mach, PisaError, Why, run_hooked};
use crate::pisa_word::{Cond, Val, Words};
use crate::smtlib::{Script, Sort, not};
use recant_emu::asm::assemble;
use recant_mir::ir::Dir;

/// At the first step: `(g, Run)` to the second `HALT` (so that the two
/// paths do not join), `(not g, Words)`.
struct Split(String, bool);

impl Hook for Split {
    fn at(&mut self, _: &mut Words, _: &str, m: &Mach, _: bool) -> Result<At, PisaError> {
        if m.pc != 0 || self.1 {
            return Ok(At::Step);
        }
        self.1 = true;
        let past = Mach { pc: 2, ..m.clone() };
        Ok(At::Replace(vec![
            (Cond::S(self.0.clone()), Replaced::Run(past)),
            (Cond::S(not(&self.0)), Replaced::Words),
        ]))
    }
}

#[test]
fn the_words_case_runs_under_its_own_condition() {
    let prog = assemble("    ADDI r1, 1\n    HALT\n    HALT\n")
        .expect("assembles")
        .machine
        .prog;
    let mut s = Script::new();
    let g = s.declare("g", Sort::Bool);
    let x = s.declare("x", Sort::Bv(32));
    let mut regs = vec![Val::C(0); 32];
    regs[1] = Val::T(x.clone());
    let mut w = Words::new(&mut s);
    let img = Image {
        prog: &prog,
        mem: 0,
        free: &[],
    };
    let start = vec![("true".to_string(), Mach::new(0, regs))];
    let mut hook = Split(g.clone(), false);
    let ends = run_hooked(&mut w, img, Dir::Forward, start, &mut hook).expect("runs");
    // the words' path: its `ADDI` ran, so it halts at the first `HALT`
    // with r1 no longer `x`
    let ran: Vec<_> = ends
        .stops
        .iter()
        .filter(|t| t.why == Why::THalt && t.m.pc == 1)
        .collect();
    assert_eq!(ran.len(), 1, "{:?}", ends.stops);
    assert_ne!(ran[0].m.regs[1], Val::T(x));
    let guard = &ran[0].guard;
    let text = s.text();
    let defined = text
        .lines()
        .find(|l| l.contains(&format!("(define-fun {guard} ")))
        .unwrap_or(guard);
    assert!(defined.contains(&not(&g)), "{guard}: {defined}");
}
