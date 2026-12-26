use super::{Site, State, Stop, Streams, run_with};
use crate::{ir::Dir, wf::Checked};

#[doc = "An execution site in the original forward procedure."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceSite {
    #[doc = "None for main, otherwise the procedure table index."]
    pub proc_index: Option<usize>,
    #[doc = "The original block index."]
    pub block: usize,
    #[doc = "The original instruction index, or None for a block link."]
    pub instr: Option<usize>,
    #[doc = "The precise head, tail, or instruction for SourceMap lookup."]
    pub site: Site,
}

impl TraceSite {
    pub(super) fn new(proc_index: Option<usize>, site: Site) -> Self {
        let (block, instr) = match site {
            Site::Instr(b, k) => (b, Some(k)),
            Site::Head(b) | Site::Tail(b) => (b, None),
        };
        Self {
            proc_index,
            block,
            instr,
            site,
        }
    }
}

#[doc = "A changed word or park flag (0 live, 1 peak, 2 NullZero)."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceDelta {
    #[doc = "Variable name, `m[address]`, or `park(variable)`."]
    pub target: String,
    #[doc = "Value before the step."]
    pub before: u32,
    #[doc = "Value after the step."]
    pub after: u32,
}

#[doc = "One attempted instruction or block-end step, in execution order."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceEvent {
    #[doc = "One-based step number."]
    pub step: u64,
    #[doc = "Procedure name."]
    pub proc: String,
    #[doc = "Direction of this activation."]
    pub dir: Dir,
    #[doc = "Call depth, with main at zero."]
    pub depth: usize,
    #[doc = "Original forward site."]
    pub site: TraceSite,
    #[doc = "Operation description."]
    pub op: String,
    #[doc = "Changes made by this step; a failing step makes none."]
    pub deltas: Vec<TraceDelta>,
}

#[doc = "An active procedure in a stop backtrace, ordered from main inward."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceFrame {
    #[doc = "Procedure name."]
    pub proc: String,
    #[doc = "Activation direction."]
    pub dir: Dir,
    #[doc = "Call depth."]
    pub depth: usize,
    #[doc = "Call site for a waiting caller, failing site for the innermost frame."]
    pub site: TraceSite,
}

#[doc = "Bounded event history and the complete execution result."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceReport {
    #[doc = "Store at cursor zero, before any attempted step."]
    pub initial_state: State,
    #[doc = "Active frames at each retained cursor, including entry and the last cursor."]
    pub frames: Vec<Vec<TraceFrame>>,
    #[doc = "The same state or stop as the untraced interpreter."]
    pub result: Result<State, Stop>,
    #[doc = "Number of attempted instruction and block-end steps."]
    pub steps: u64,
    #[doc = "At least one event was omitted by the event limit."]
    pub truncated: bool,
    #[doc = "Execution prefix, at most max_events entries."]
    pub events: Vec<TraceEvent>,
    #[doc = "The failing site, including failures before the first step."]
    pub stop_site: Option<TraceSite>,
    #[doc = "Active call stack on failure, empty on success."]
    pub backtrace: Vec<TraceFrame>,
    #[doc = "Live logical store on failure, before the failed step's effects."]
    pub store_at_stop: Option<State>,
}

#[doc = "Trace run_state without changing its fuel or iteration budget semantics."]
pub fn run_traced(
    c: &Checked,
    dir: Dir,
    fuel: u32,
    budget: u32,
    start: State,
    max_events: usize,
) -> TraceReport {
    run_traced_io(
        c,
        dir,
        (fuel, budget),
        start,
        &mut Streams::default(),
        max_events,
    )
}

#[doc = "Trace execution with shared input/output streams; zero max_events retains no events."]
pub fn run_traced_io(
    c: &Checked,
    dir: Dir,
    limits: (u32, u32),
    start: State,
    streams: &mut Streams,
    max_events: usize,
) -> TraceReport {
    execute(
        c,
        dir,
        (limits.0, limits.1, u64::MAX),
        start,
        streams,
        max_events,
    )
}

#[doc = "Trace with the same hard step bound, fuel and budget as run_bounded."]
pub fn run_traced_bounded(
    c: &Checked,
    dir: Dir,
    limit: u32,
    start: State,
    max_events: usize,
) -> TraceReport {
    execute(
        c,
        dir,
        (limit, limit, u64::from(limit)),
        start,
        &mut Streams::default(),
        max_events,
    )
}

fn execute(
    c: &Checked,
    dir: Dir,
    limits: (u32, u32, u64),
    start: State,
    streams: &mut Streams,
    max_events: usize,
) -> TraceReport {
    let mut observer = super::trace_state::TraceCollector::new(c, start.clone(), max_events);
    let result = run_with(
        c,
        dir,
        limits.0,
        (limits.1, limits.2),
        (start, streams),
        |_| {},
        (&mut None, &mut observer),
    );
    observer.finish(c, dir, result)
}
