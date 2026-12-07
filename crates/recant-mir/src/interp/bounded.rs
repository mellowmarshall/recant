use super::{Seen, State, Stop, Streams, run_with};
use crate::ir::Dir;
use crate::wf::Checked;

#[doc = "Run with a hard instruction/block-end bound and matching fuel and loop budget. Exhaustion returns SFuel."]
pub fn run_bounded(
    c: &Checked,
    dir: Dir,
    limit: u32,
    start: State,
    seen: impl FnMut(Seen<'_>),
) -> Result<State, Stop> {
    run_bounded_io(c, dir, limit, start, &mut Streams::default(), seen)
}

#[doc = "Run with a hard instruction bound and shared I/O streams."]
pub fn run_bounded_io(
    c: &Checked,
    dir: Dir,
    limit: u32,
    start: State,
    streams: &mut Streams,
    seen: impl FnMut(Seen<'_>),
) -> Result<State, Stop> {
    run_with(
        c,
        dir,
        limit,
        (limit, u64::from(limit)),
        (start, streams),
        seen,
        (&mut None, &mut ()),
    )
    .map_err(|at| at.stop)
}

pub(super) fn next_site(act: &super::Act<'_, '_>) -> super::Site {
    use super::Site;
    let len = act.p.blocks[act.block].body.len();
    if act.pc < len {
        let index = match act.dir {
            Dir::Forward => act.pc,
            Dir::Backward => len - 1 - act.pc,
        };
        Site::Instr(act.block, index)
    } else {
        match act.dir {
            Dir::Forward => Site::Tail(act.block),
            Dir::Backward => Site::Head(act.block),
        }
    }
}
