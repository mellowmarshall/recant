use super::{Seen, State, Stop, Streams, run_with};
use crate::ir::{Dir, MemOp};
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

/// Record successful memory operations, including reads and unchanged exchanges.
pub(crate) fn run_with_accesses(
    c: &Checked,
    limit: u32,
    start: State,
    seen: impl FnMut(Seen<'_>),
    accesses: &mut Vec<(bool, u32)>,
) -> Result<State, Stop> {
    struct Accesses<'a>(&'a mut Vec<(bool, u32)>);

    impl super::trace_state::Observer for Accesses<'_> {
        fn memory(&mut self, op: MemOp, addr: u32) {
            self.0.push((op == MemOp::Exch, addr));
        }
    }

    run_with(
        c,
        Dir::Forward,
        limit,
        (limit, u64::from(limit)),
        (start, &mut Streams::default()),
        seen,
        (&mut None, &mut Accesses(accesses)),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluated_addresses_include_unchanged_accesses_in_execution_order() {
        let src = recant_syntax::parse(
            "a x procedure f x ^= m[a]; a += 1; x <=> m[a] procedure main call f; uncall f",
        )
        .unwrap();
        let m = crate::lower::lower(&src).unwrap();
        let c = crate::wf::check(&m).unwrap();
        let start = State::flat(2, &[0, 0, 0, 0]).unwrap();
        let mut accesses = Vec::new();
        let result = run_with_accesses(&c, 20, start.clone(), |_| {}, &mut accesses);
        assert_eq!(result, Ok(start));
        assert_eq!(accesses, [(false, 0), (true, 1), (true, 1), (false, 0)]);
    }
}
