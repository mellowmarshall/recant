#![doc = "The `--zero-burn` gate of `recant mir`, `run`, `debug`, `fuzz`, `bench`, `diff`, `profile` and `analyze`: the burn and unburn instructions of a lowered (or `--opt`) R-MIR module."]

use crate::exit::Exit;
use crate::stages;
use recant_mir::ir::{FlagOp, Instr, Module, Proc};

pub(crate) fn burns<'a>(procs: impl IntoIterator<Item = &'a Proc>) -> usize {
    procs
        .into_iter()
        .flat_map(|p| &p.blocks)
        .flat_map(|b| &b.body)
        .filter(|i| {
            matches!(
                i,
                Instr::Flag {
                    op: FlagOp::Burn | FlagOp::Unburn,
                    ..
                }
            )
        })
        .count()
}

pub(crate) fn module_burns(m: &Module) -> usize {
    burns(std::iter::once(&m.main).chain(&m.procs))
}

pub(crate) fn detail(place: &str, burns: usize) -> String {
    format!("{place} contains {burns} burn/unburn instruction(s)")
}

pub(crate) fn refusal(place: &str, burns: usize) -> Exit {
    stages::fail(
        Exit::Diagnostics,
        format!("error: --zero-burn failed: {}", detail(place, burns)),
    )
}

pub(crate) fn refuse(file: &str, m: &Module) -> Result<(), Exit> {
    match module_burns(m) {
        0 => Ok(()),
        n => Err(refusal(file, n)),
    }
}
