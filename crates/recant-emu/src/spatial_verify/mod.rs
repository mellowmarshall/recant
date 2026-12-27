#![doc = "Bounded differential execution of spatial PISA-T images. Cycles are one-based debugger ticks. Transfer indices count sends from zero."]

mod clock;
mod diff;
mod fault;
mod report;
mod trace;

use crate::spatial_cluster::{ChannelId, ClusterError, IslandId, SpatialClusterSpec};
use std::collections::BTreeMap;

pub use clock::SchedulePolicy;
pub use diff::{Comparison, Divergence, Locations, compare_traces};
pub use fault::{Fault, FaultReport, Outcome};
pub use report::{CaseReport, PolicyReport, SCHEMA, SuiteReport};
pub use trace::{Cycle, FifoSample, IslandSample, MAX_TRACE_CYCLES, Metrics, Trace, record};

#[doc = "A refused run. Only failures after a validated injection are fault evidence."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyError {
    #[doc = "The cluster failed validation or execution."]
    Cluster(ClusterError),
    #[doc = "Pending work remains at the trace bound."]
    CycleLimit,
    #[doc = "Bit flips require a nonempty mask within the word width."]
    InvalidMask(u32),
    #[doc = "No such forward tick."]
    InvalidCycle(usize),
    #[doc = "The channel has no send at this zero-based index."]
    InvalidTransfer(ChannelId, usize),
    #[doc = "No matching commit was executed."]
    InvalidHorizon(IslandId, ChannelId),
    #[doc = "Reverse execution crossed a fence or refused at a different location."]
    FenceViolation,
    #[doc = "The clean trace failed to restore its entry or commit checkpoint."]
    Restoration(Locations),
    #[doc = "The case name occurs twice."]
    DuplicateCase(String),
}

impl From<ClusterError> for VerifyError {
    fn from(value: ClusterError) -> Self {
        Self::Cluster(value)
    }
}

impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "spatial verification {self:?}")
    }
}

impl std::error::Error for VerifyError {}

#[doc = "Compare the same image with two deterministic issue policies."]
pub fn compare_schedules(
    spec: &SpatialClusterSpec,
    left: SchedulePolicy,
    right: SchedulePolicy,
) -> Result<Comparison, VerifyError> {
    Ok(compare_traces(&record(spec, left)?, &record(spec, right)?))
}

#[doc = "Compare direct and optimized executable images with common island and channel IDs. Program lengths and HALT addresses can differ."]
pub fn compare_images(
    left: &SpatialClusterSpec,
    right: &SpatialClusterSpec,
    policy: SchedulePolicy,
) -> Result<Comparison, VerifyError> {
    Ok(compare_traces(
        &record(left, policy)?,
        &record(right, policy)?,
    ))
}

#[doc = "Validate the clean traversal before applying exactly one fault to a fresh session."]
pub fn inject_fault(
    spec: &SpatialClusterSpec,
    policy: SchedulePolicy,
    fault: Fault,
) -> Result<FaultReport, VerifyError> {
    fault::verify(spec, &record(spec, policy)?, fault)
}

#[doc = "Use clock-driven execution as the reference. Exercise each policy, each island with a writable register, every transmitted word and each commit channel."]
pub fn run_suite<S: Into<String>>(
    cases: impl IntoIterator<Item = (S, SpatialClusterSpec)>,
) -> Result<SuiteReport, VerifyError> {
    let mut reports = BTreeMap::new();
    for (name, spec) in cases {
        let name = name.into();
        if reports.contains_key(&name) {
            return Err(VerifyError::DuplicateCase(name));
        }
        let reference = record(&spec, SchedulePolicy::ClockDriven)?;
        let mut policies = BTreeMap::new();
        for policy in SchedulePolicy::ALL {
            let other;
            let clean = if policy == reference.policy {
                &reference
            } else {
                other = record(&spec, policy)?;
                &other
            };
            let faults = fault::matrix(clean)
                .into_iter()
                .map(|fault| fault::verify(&spec, clean, fault))
                .collect::<Result<_, _>>()?;
            policies.insert(
                policy,
                PolicyReport {
                    comparison: compare_traces(&reference, clean),
                    faults,
                },
            );
        }
        let links = spec.channels.iter().map(|c| (c.id, c.link)).collect();
        reports.insert(name, CaseReport { links, policies });
    }
    Ok(SuiteReport { cases: reports })
}
