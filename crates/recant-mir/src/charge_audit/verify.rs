#![doc = "Structural involution verification (`invert(invert(m)) == m`) and bounded forward+reverse roundtrip checks."]

use super::{InvolutionCheck, RoundtripCheck, RoundtripConfig, RoundtripOutcome};
use crate::interp::{self, State, Stop};
use crate::invert;
use crate::ir::{Dir, Module};
use crate::park;
use crate::print;
use crate::wf::{self, Checked};

pub(super) fn check_involution(m: &Module) -> InvolutionCheck {
    let inv = invert::module(m);
    let inv_inv = invert::module(&inv);
    let module_ir_equal = inv_inv == *m;
    let module_text_equal = print::print(&inv_inv) == print::print(m);
    let all_procs_ir_equal = m.procs.iter().all(|p| invert::proc(&invert::proc(p)) == *p);
    let inv_checked = wf::check(&inv);
    let inverse_wf_valid = inv_checked.is_ok();
    let inverse_park_valid = inv_checked.as_ref().is_ok_and(|c| park::check(c).is_ok());
    let holds = module_ir_equal && module_text_equal && all_procs_ir_equal;
    InvolutionCheck {
        module_ir_equal,
        module_text_equal,
        all_procs_ir_equal,
        inverse_wf_valid,
        inverse_park_valid,
        holds,
    }
}

pub(super) fn check_roundtrip(
    checked: Option<&Checked<'_>>,
    cfg: &RoundtripConfig,
) -> RoundtripCheck {
    let Some(checked) = checked else {
        return RoundtripCheck {
            initial_store: cfg.initial_store.clone(),
            step_limit: cfg.step_limit,
            forward_steps: 0,
            backward_steps: 0,
            inverse_module_steps: 0,
            forward_result: None,
            outcome: RoundtripOutcome::SkippedMalformed,
            parity_verified: false,
        };
    };
    let m = checked.module();
    let Some(start) = State::flat(m.vars.len(), &cfg.initial_store) else {
        return RoundtripCheck {
            initial_store: cfg.initial_store.clone(),
            step_limit: cfg.step_limit,
            forward_steps: 0,
            backward_steps: 0,
            inverse_module_steps: 0,
            forward_result: None,
            outcome: RoundtripOutcome::InvalidStoreWidth {
                expected_min: m.vars.len(),
                provided: cfg.initial_store.len(),
            },
            parity_verified: false,
        };
    };
    let mut forward_steps = 0u64;
    let mid =
        match interp::run_bounded(checked, Dir::Forward, cfg.step_limit, start.clone(), |_| {
            forward_steps += 1;
        }) {
            Ok(state) => state,
            Err(stop) => {
                return RoundtripCheck {
                    initial_store: cfg.initial_store.clone(),
                    step_limit: cfg.step_limit,
                    forward_steps,
                    backward_steps: 0,
                    inverse_module_steps: 0,
                    forward_result: None,
                    outcome: RoundtripOutcome::ForwardStopped { stop },
                    parity_verified: false,
                };
            }
        };
    let forward_result = Some(mid.words());
    let mut backward_steps = 0u64;
    let back = interp::run_bounded(checked, Dir::Backward, cfg.step_limit, mid.clone(), |_| {
        backward_steps += 1;
    });
    let inv = invert::module(m);
    let mut inverse_module_steps = 0u64;
    let inv_fwd = wf::check(&inv).ok().map(|inv_checked| {
        interp::run_bounded(
            &inv_checked,
            Dir::Forward,
            cfg.step_limit,
            mid.clone(),
            |_| {
                inverse_module_steps += 1;
            },
        )
    });
    let outcome = evaluate_roundtrip_outcome(&start, back, inv_fwd);
    let parity_verified = outcome == RoundtripOutcome::Matched;
    RoundtripCheck {
        initial_store: cfg.initial_store.clone(),
        step_limit: cfg.step_limit,
        forward_steps,
        backward_steps,
        inverse_module_steps,
        forward_result,
        outcome,
        parity_verified,
    }
}

fn evaluate_roundtrip_outcome(
    start: &State,
    back: Result<State, Stop>,
    inv_fwd: Option<Result<State, Stop>>,
) -> RoundtripOutcome {
    match (back, inv_fwd) {
        (Ok(back_state), Some(Ok(inv_state))) => {
            if back_state == *start && inv_state == *start {
                RoundtripOutcome::Matched
            } else {
                RoundtripOutcome::Mismatch {
                    expected: start.words(),
                    actual: back_state.words(),
                    inverse_actual: Some(inv_state.words()),
                }
            }
        }
        (Ok(back_state), None) => {
            if back_state != *start {
                RoundtripOutcome::Mismatch {
                    expected: start.words(),
                    actual: back_state.words(),
                    inverse_actual: None,
                }
            } else {
                RoundtripOutcome::InverseMalformed
            }
        }
        (Ok(back_state), Some(Err(inv_stop))) => {
            if back_state != *start {
                RoundtripOutcome::Mismatch {
                    expected: start.words(),
                    actual: back_state.words(),
                    inverse_actual: None,
                }
            } else {
                RoundtripOutcome::BackwardStopped {
                    stop: inv_stop,
                    inverse_stop: Some(inv_stop),
                }
            }
        }
        (Err(stop), inv_res) => RoundtripOutcome::BackwardStopped {
            stop,
            inverse_stop: inv_res.and_then(Result::err),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::Cell;

    #[test]
    fn inverse_wf_failure_breaks_roundtrip_parity_distinct_from_backward_stop() {
        let start = State {
            vars: vec![Cell::live(7)],
            mem: Vec::new(),
        };
        let outcome = evaluate_roundtrip_outcome(&start, Ok(start.clone()), None);
        assert_eq!(outcome, RoundtripOutcome::InverseMalformed);
        assert_ne!(outcome, RoundtripOutcome::Matched);
        assert_eq!(outcome.kind_str(), "inverse_malformed");

        let mismatch = evaluate_roundtrip_outcome(
            &start,
            Ok(State {
                vars: vec![Cell::live(9)],
                mem: Vec::new(),
            }),
            None,
        );
        assert!(matches!(mismatch, RoundtripOutcome::Mismatch { .. }));
    }
}
