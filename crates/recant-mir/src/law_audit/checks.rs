use super::l8_trace::{self, Trace};
use super::{LawAuditConfig, LawAuditReport, LawVerdict};
use crate::charge_audit;
use crate::cost::{self, Events, ProcId, WORD_BITS};
use crate::interp::{self, Ran, Seen, Site, State, Stop};
use crate::invert::{self, Oriented};
use crate::ir::{Dir, FlagOp, Instr, Module};
use crate::wf::{self, Checked};

fn check_aliases(m: &Module, verdict: &mut LawVerdict) {
    for p in m.procs.iter().chain([&m.main]) {
        for (b, block) in p.blocks.iter().enumerate() {
            for (k, i) in block.body.iter().enumerate() {
                let alias = match i {
                    Instr::Update { src, dst, e, .. }
                    | Instr::Mem {
                        src, dst, addr: e, ..
                    } => e.reads(*src) || e.reads(*dst),
                    Instr::Swap { src, dst } => src.0 == src.1 || dst.0 == dst.1,
                    Instr::Call { .. } | Instr::Flag { .. } => false,
                };
                if alias {
                    verdict.fail(format!(
                        "self-aliasing instruction in {} at b{b}:i{k}",
                        p.name
                    ));
                    return;
                }
            }
        }
    }
}

pub(super) fn run(m: &Module, cfg: &LawAuditConfig, r: &mut LawAuditReport) {
    check_aliases(m, &mut r.l2);
    let checked = match wf::check(m) {
        Ok(c) => c,
        Err(errors) => {
            let why = format!("ill-formed R-MIR: {}", errors[0]);
            for verdict in [&mut r.l1, &mut r.l2, &mut r.l3, &mut r.l4, &mut r.l5] {
                verdict.fail(&why);
            }
            if cfg.has_secrets() {
                r.l8.fail(why);
            }
            return;
        }
    };
    let charge = charge_audit::audit(m);
    if !charge.involution.holds || !charge.involution.inverse_wf_valid {
        r.l1.fail("structural involution or inverse well-formedness failed");
    }
    if !charge.park_valid || !charge.involution.inverse_park_valid {
        r.l4.fail(&charge.classification_reason);
    }
    for p in charge.procs.iter().chain([&charge.main]) {
        if let Some(why) = &p.burn_unbounded_reason {
            r.l3.fail(format!("unbounded burn in {}: {why}", p.name));
        }
        if !p.all_values_clean {
            r.l4.fail(format!("unclean charge lifetime in {}", p.name));
        }
    }
    let bounds = cost::infer(m);
    for (p, bound) in m
        .procs
        .iter()
        .chain([&m.main])
        .zip(bounds.procs.iter().chain([&bounds.main]))
    {
        if let Err(why) = bound {
            r.l5.fail(format!("unbounded {}: {}", p.name, why.reason(m)));
        }
    }
    let limits = Limits {
        burn_words: charge.main.worst_case_burn_words,
        events: bounds.main.ok(),
    };
    for group in l8_trace::groups(cfg, m.vars.len(), &mut r.l8) {
        let mut baseline = None;
        for &i in &group {
            let trace = run_input(&checked, cfg, i, &limits, r);
            if cfg.has_secrets() {
                if let Some(first) = &baseline {
                    trace.compare(first, group[0], i, &mut r.l8);
                    r.comparisons += 1;
                } else {
                    baseline = Some(trace);
                }
            }
        }
    }
    if cfg.has_secrets() {
        l8_trace::check_direct(&checked, cfg, &mut r.l8);
    }
}

struct Limits {
    burn_words: Option<u64>,
    events: Option<Events>,
}

impl Limits {
    fn check(&self, i: usize, actual: Events, l3: &mut LawVerdict, l5: &mut LawVerdict) {
        let burns = actual.0[1] / WORD_BITS;
        if self.burn_words.is_none_or(|cap| burns > cap) {
            l3.fail(format!(
                "input {i} has {burns} burns without a sufficient static bound"
            ));
        }
        if self.events.is_none_or(|cap| !actual.within(cap)) {
            l5.fail(format!("input {i} exceeds inferred event bounds"));
        }
    }
}

type Horizon = (ProcId, Site, FlagOp);

fn horizon(step: Seen<'_>) -> Option<Horizon> {
    if let Ran::Instr(Oriented::Flag { op, .. }) = step.ran
        && (matches!(op, FlagOp::Burn | FlagOp::Unburn) || op.is_io())
    {
        return Some((step.proc, step.site, op));
    }
    None
}

fn run_input(
    c: &Checked<'_>,
    cfg: &LawAuditConfig,
    i: usize,
    limits: &Limits,
    r: &mut LawAuditReport,
) -> Trace {
    let start = State::flat(c.module().vars.len(), &cfg.inputs[i]).expect("validated width");
    let mut trace = Trace::default();
    let mut events = Events::default();
    let mut last = None;
    let mut count = |step: Seen<'_>| {
        events = events.plus(match step.ran {
            Ran::Instr(op) => Events::of(op),
            Ran::End(_) => Events::end(),
        });
        if let Some((p, site, op)) = horizon(step) {
            last = Some((p, site, invert::flag(op)));
        }
    };
    let result = if cfg.has_secrets() {
        let mut accesses = Vec::new();
        let result = interp::run_with_accesses(
            c,
            cfg.step_limit,
            start.clone(),
            |step| {
                count(step);
                trace.record(step);
            },
            &mut accesses,
        );
        trace.accesses = accesses;
        result
    } else {
        interp::run_bounded(c, Dir::Forward, cfg.step_limit, start.clone(), count)
    };
    limits.check(i, events, &mut r.l3, &mut r.l5);
    match result {
        Err(stop) => {
            let why = format!("input {i} stopped forward with {stop}");
            for verdict in [&mut r.l1, &mut r.l3, &mut r.l4, &mut r.l5] {
                verdict.fail(&why);
            }
            if cfg.has_secrets() {
                r.l8.fail(why);
            }
        }
        Ok(end) => {
            if end.vars.iter().any(|cell| cell.park.is_some()) {
                r.l4.fail(format!("input {i} halted with parked variables"));
            }
            let mut reached = None;
            let back = interp::run_bounded(c, Dir::Backward, cfg.step_limit, end, |step| {
                reached = horizon(step);
            });
            match back {
                Err(Stop::Horizon) if last.is_some() && reached == last => {
                    r.horizons += 1;
                    r.l1.exempt("SHorizon at the inverse of an executed burn or I/O crossing");
                }
                Err(stop) => {
                    r.l1.fail(format!("input {i} stopped in reverse with {stop}"))
                }
                Ok(state) if last.is_none() && restored(&start, &state) => r.restored += 1,
                Ok(_) => r.l1.fail(format!("input {i} did not reverse exactly")),
            }
        }
    }
    trace
}

fn restored(start: &State, back: &State) -> bool {
    start == back
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoration_includes_flags_memory_and_words() {
        let start = State::flat(1, &[0, 9]).unwrap();
        let mut back = start.clone();
        for mode in [true, false] {
            back.vars[0].park = Some(mode);
            assert!(!restored(&start, &back));
        }
        back = start.clone();
        back.mem[0] = 0;
        assert!(!restored(&start, &back));
        back = start.clone();
        back.vars[0].w = 1;
        assert!(!restored(&start, &back));
    }

    #[test]
    fn independent_burn_and_event_overruns_are_refuted() {
        let limits = Limits {
            burn_words: Some(0),
            events: Some(Events::end()),
        };
        let mut l3 = LawVerdict::Pass;
        let mut l5 = LawVerdict::Pass;
        limits.check(0, Events::end().times(2), &mut l3, &mut l5);
        assert!(matches!(l5, LawVerdict::Fail { .. }));
        assert_eq!(l3, LawVerdict::Pass);
        limits.check(1, Events([0, WORD_BITS, 0, 0, 0, 0, 0]), &mut l3, &mut l5);
        assert!(matches!(l3, LawVerdict::Fail { .. }));
    }
}
