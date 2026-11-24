//! The flow check of a threaded pair (#791, [`crate::backend_flow_pair`]):
//! a fork tail's label into a threaded block, composed through it.
//!
//! The fork tail `A` computes its condition in a home register `c`
//! directly (no condition code: [`CondForm::Bool`] on a register that is
//! not `Layout::cond`), and the conditional entry `C` clears its own in a
//! home register `d` the same way, so the threaded block, which has no
//! code, neither clears nor computes one. From `A`'s tail end, on each
//! case of `c` that takes the threaded label and each case of `d` (one,
//! the same, where `d` is `c`), the paths must end where R-MIR goes: at
//! `C`'s head code where `C`'s assertion holds for the entry label, else
//! with `TCome`. The instance there is the pair of these labels, on
//! `c` and `d` in that order.

use crate::backend_flow::{CondFact, CondForm, End, Flows};
use recant_backend::Target;
use recant_backend::flow::thread::Thread;
use recant_mir::ir::Fork;
use std::collections::BTreeSet;

/// The paths through the threaded block `th` (module doc): from `e`, the
/// end of the tail code of the block whose head code starts at `own`
/// (`heads`: every head code's start), whose condition fact is `tail`
/// with `c`'s case `x`; into the fork head `g` whose head code starts at
/// `to` and clears `head`.
pub(crate) fn through(
    fl: &mut Flows,
    t: Target,
    (e, own, heads): (u32, u32, &BTreeSet<u32>),
    (tail, x): (CondFact, bool),
    (th, g, to, head): (Thread, &Fork, u32, Option<CondFact>),
) -> Result<(), String> {
    let (c, _, cf) = tail;
    let (d, q, df) = head.ok_or("a threaded block into an entry with no head code")?;
    let cond = fl.p.layout.cond();
    if cf != CondForm::Bool || df != CondForm::Bool || c == cond || d == cond {
        return Err("a threaded block between condition codes".into());
    }
    let i = fl.take(t, e, &[crate::backend_flow_pair::PAIR], 0)?;
    let labels = [t.link('s', th.jump), t.link('t', th.entry)];
    if i.regs != [c, d] || i.labels != labels {
        return Err(format!(
            "the pair at {e} is {:?} {:?}, not {:?} {labels:?}",
            i.regs,
            i.labels,
            [c, d]
        ));
    }
    let ys = match c == d {
        true => vec![x],
        false => vec![true, false],
    };
    for y in ys {
        // `d` not 0 exactly when the entry's label `X` holds
        let holds = (th.entry == g.labels[0]) == (y ^ q);
        let want = match holds {
            true => End::Land(to),
            false => End::Stop,
        };
        if fl.follow(t, e, &[(c, x), (d, y)], heads, own)? != want {
            return Err(format!("with c {x} and d {y}, not {want:?}"));
        }
    }
    Ok(())
}
