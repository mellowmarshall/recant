//! Spatial fabric executor built directly on [`GalsExecutor`] with strict
//! fail-closed validation and explicit [`CommitHorizon`] boundary enforcement.

use std::collections::BTreeSet;

use crate::gals_exec::{Dir, GalsError, GalsExecutor, GalsState};
use crate::hetero_bridge::{IslandSpec, valid_price};
use crate::kernels::Plan;
use crate::op::Op;

use super::channel::{LinkProfile, build_profile, link_stats};
use super::horizon::{
    CommitHorizon, HorizonEvent, HorizonTracker, ReplayStep, SpatialIslandRun, SpatialRunStats,
};
use super::{SpatialChannel, SpatialFabricError};

type Port = (usize, usize);

fn check_ports(
    plans: &[(IslandSpec, Plan)],
    channels: &[SpatialChannel],
) -> Result<(), SpatialFabricError> {
    let mut required = BTreeSet::<(Port, bool)>::new();
    for ch in channels {
        if ch.from.0 == ch.to.0 {
            return Err(SpatialFabricError::SelfLoop { island: ch.from.0 });
        }
        required.insert((ch.from, true));
        required.insert((ch.to, false));
    }
    let mut missing = required.clone();
    for (id, (_, plan)) in plans.iter().enumerate() {
        let config = &plan.config;
        for slot in config.segments.iter().flat_map(|s| &s.slots) {
            for (pe, &op) in slot.iter().enumerate() {
                let Some(port) = op.dir().and_then(|d| config.topo.port(pe, d)) else {
                    continue;
                };
                let side = (
                    (id, port),
                    matches!(op, Op::Send { .. } | Op::Unsend { .. }),
                );
                if matches!(op, Op::Unsend { .. } | Op::Unrecv { .. }) && required.contains(&side) {
                    return Err(SpatialFabricError::Invalid("inverse move on channel"));
                }
                if matches!(op, Op::Unsend { .. }) {
                    return Err(SpatialFabricError::Invalid("unsend on external output"));
                }
                missing.remove(&side);
            }
        }
    }
    if !missing.is_empty() {
        return Err(SpatialFabricError::Invalid(
            "missing or misdirected channel port",
        ));
    }
    Ok(())
}

fn build_gals(
    islands: &[IslandSpec],
    plans: &[Plan],
    channels: &[SpatialChannel],
) -> Result<(GalsExecutor, Vec<LinkProfile>), SpatialFabricError> {
    let mut profiles = Vec::with_capacity(channels.len());
    let mut prebuilt = Vec::with_capacity(channels.len());
    for ch in channels {
        if ch.from.0 == ch.to.0 {
            return Err(SpatialFabricError::SelfLoop { island: ch.from.0 });
        }
        if ch.from.0 >= islands.len() || ch.to.0 >= islands.len() {
            return Err(SpatialFabricError::Invalid("channel island index"));
        }
        let (channel, profile) = build_profile(ch.spec, &islands[ch.from.0], &islands[ch.to.0])?;
        profiles.push(profile);
        prebuilt.push(channel);
    }
    let gals_plans = islands
        .iter()
        .zip(plans.iter().cloned())
        .map(|(spec, plan)| (spec.clock, plan))
        .collect();
    let routes = channels
        .iter()
        .zip(prebuilt)
        .map(|(ch, built)| (ch.from, ch.to, built));
    let machine = GalsExecutor::connect(gals_plans, routes, |built, _, _| Ok(built))?;
    Ok((machine, profiles))
}

/// Reversible multi-island spatial fabric executor enforcing swappable
/// 4-link physical descriptors and explicit irreversible [`CommitHorizon`]s.
pub struct SpatialFabricExecutor {
    machine: GalsExecutor,
    islands: Vec<IslandSpec>,
    plans: Vec<Plan>,
    channels: Vec<SpatialChannel>,
    profiles: Vec<LinkProfile>,
    island_port_counts: Vec<usize>,
    bound_tx_ports: BTreeSet<Port>,
    history: Vec<ReplayStep>,
    tracker: HorizonTracker,
}

impl SpatialFabricExecutor {
    /// Construct and strictly validate a multi-island 4-link spatial fabric.
    pub fn new(
        specs_and_plans: Vec<(IslandSpec, Plan)>,
        channels: &[SpatialChannel],
    ) -> Result<Self, SpatialFabricError> {
        if specs_and_plans.len() < 2 {
            return Err(SpatialFabricError::Invalid("need at least two islands"));
        }
        let mut names = BTreeSet::new();
        for (spec, _) in &specs_and_plans {
            if spec.name.trim().is_empty() {
                return Err(SpatialFabricError::Invalid("empty island name"));
            }
            if !names.insert(spec.name.clone()) {
                return Err(SpatialFabricError::DuplicateIslandName(spec.name.clone()));
            }
            if !valid_price(spec.pj_per_op) {
                return Err(SpatialFabricError::Invalid("island energy"));
            }
            spec.clock.validate()?;
        }
        check_ports(&specs_and_plans, channels)?;
        let (islands, plans): (Vec<_>, Vec<_>) = specs_and_plans.into_iter().unzip();
        let island_port_counts = plans.iter().map(|p| p.config.topo.ports()).collect();
        let bound_tx_ports = channels.iter().map(|c| c.from).collect();
        let (machine, profiles) = build_gals(&islands, &plans, channels)?;
        Ok(Self {
            machine,
            islands,
            plans,
            channels: channels.to_vec(),
            profiles,
            island_port_counts,
            bound_tx_ports,
            history: Vec::new(),
            tracker: HorizonTracker::new(),
        })
    }

    fn current_dir_internal_words(&self) -> u64 {
        self.machine.stats().links.iter().map(|l| l.words).sum()
    }

    /// Inspect full reversible island and channel state without draining ports.
    pub fn state(&self) -> GalsState {
        self.machine.state()
    }

    /// Active traversal direction.
    pub fn direction(&self) -> Dir {
        self.machine.direction()
    }

    /// Inspect current [`CommitHorizon`] accounting.
    pub fn horizon(&self) -> &CommitHorizon {
        &self.tracker.horizon
    }

    /// Advance up to `max_ticks` scheduled edges in `dir`.
    /// Fails closed with [`SpatialFabricError::HorizonNotReversible`] when
    /// attempting [`Dir::Backward`] across a committed external horizon.
    pub fn advance(&mut self, dir: Dir, max_ticks: u64) -> Result<bool, SpatialFabricError> {
        if dir == Dir::Backward {
            self.tracker.check_reversible()?;
        }
        if self.machine.direction() != dir {
            let cur = self.current_dir_internal_words();
            self.tracker.prior_internal_words =
                self.tracker.prior_internal_words.saturating_add(cur);
        }
        let res = self.machine.advance(dir, max_ticks);
        self.history.push(ReplayStep {
            dir,
            max_ticks,
            outcome: res.clone().map_err(Box::new),
        });
        self.tracker
            .sync_internal_words(self.current_dir_internal_words());
        Ok(res?)
    }

    /// Run `dir` to completion within `max_ticks` scheduled edges.
    pub fn run(&mut self, dir: Dir, max_ticks: u64) -> Result<(), SpatialFabricError> {
        if !self.advance(dir, max_ticks)? {
            return Err(SpatialFabricError::Gals(GalsError::StepLimitExceeded));
        }
        Ok(())
    }

    /// Commit uncommitted ready words on one external (unbound) output port.
    pub fn commit_horizon(
        &mut self,
        label: impl Into<String>,
        island: usize,
        port: usize,
    ) -> Result<HorizonEvent, SpatialFabricError> {
        let port_count = *self
            .island_port_counts
            .get(island)
            .ok_or(SpatialFabricError::Invalid("horizon island index"))?;
        self.tracker
            .sync_internal_words(self.current_dir_internal_words());
        let state = self.machine.state();
        let elapsed_ps = self.machine.stats().elapsed_ps;
        self.tracker.commit_port(
            label.into(),
            island,
            port,
            port_count,
            &self.bound_tx_ports,
            &state,
            elapsed_ps,
            &self.history,
        )
    }

    /// Commit every unbound external output port on `island` holding ready words.
    pub fn commit_external_outputs(
        &mut self,
        label_prefix: impl AsRef<str>,
        island: usize,
    ) -> Result<Vec<HorizonEvent>, SpatialFabricError> {
        let prefix = label_prefix.as_ref();
        if prefix.trim().is_empty() {
            return Err(SpatialFabricError::Invalid("empty horizon label"));
        }
        let port_count = *self
            .island_port_counts
            .get(island)
            .ok_or(SpatialFabricError::Invalid("horizon island index"))?;
        let state = self.machine.state();
        let ready =
            self.tracker
                .uncommitted_ports(island, port_count, &self.bound_tx_ports, &state);
        if ready.is_empty() {
            return Err(SpatialFabricError::Invalid(
                "no uncommitted external words ready",
            ));
        }
        let mut events = Vec::with_capacity(ready.len());
        for port in ready {
            events.push(self.commit_horizon(format!("{prefix}:p{port}"), island, port)?);
        }
        Ok(events)
    }

    /// Restore the machine and commit horizon to the exact pre-commit state.
    pub fn restore_pre_commit(&mut self) -> Result<GalsState, SpatialFabricError> {
        let checkpoint = self.tracker.checkpoint()?;
        if self.history != checkpoint.history {
            let (mut rebuilt, profiles) = build_gals(&self.islands, &self.plans, &self.channels)?;
            for step in &checkpoint.history {
                if rebuilt.advance(step.dir, step.max_ticks).map_err(Box::new) != step.outcome {
                    return Err(SpatialFabricError::Invalid("pre-commit replay mismatch"));
                }
            }
            if rebuilt.state() != checkpoint.state {
                return Err(SpatialFabricError::Invalid(
                    "pre-commit checkpoint state mismatch",
                ));
            }
            self.machine = rebuilt;
            self.profiles = profiles;
        }
        self.history = self.tracker.apply_restored()?;
        Ok(self.machine.state())
    }

    /// Read committed traversal statistics for the current direction.
    pub fn stats(&self) -> SpatialRunStats {
        let run = self.machine.stats();
        let direction = self.machine.direction();
        let islands: Vec<_> = self
            .islands
            .iter()
            .zip(run.islands)
            .zip(self.machine.issued_ops())
            .map(|((spec, ticks), issued_ops)| {
                let edges = ticks.active_ticks + ticks.send_stalls + ticks.recv_stalls;
                let clock = spec.clock;
                let elapsed_ps = if edges == 0 {
                    0
                } else {
                    u128::from(clock.phase_ps) + u128::from(edges) * u128::from(clock.period_ps)
                };
                SpatialIslandRun {
                    spec: spec.clone(),
                    ticks,
                    issued_ops,
                    elapsed_ps,
                    compute_pj: issued_ops as f64 * spec.pj_per_op,
                }
            })
            .collect();
        let links: Vec<_> = self
            .channels
            .iter()
            .zip(&self.profiles)
            .zip(run.links)
            .map(|((ch, profile), traffic)| link_stats(*ch, *profile, direction, traffic))
            .collect();
        let internal_words: u64 = links.iter().map(|l| l.traffic.words).sum();
        let eo_events: u128 = links.iter().map(|l| u128::from(l.eo_events)).sum();
        let oe_events: u128 = links.iter().map(|l| u128::from(l.oe_events)).sum();
        let total_send_stalls: u64 = islands.iter().map(|i| i.ticks.send_stalls).sum();
        let total_recv_stalls: u64 = islands.iter().map(|i| i.ticks.recv_stalls).sum();
        let compute_pj: f64 = islands.iter().map(|i| i.compute_pj).sum();
        let transport_pj: f64 = links.iter().map(|l| l.transport_pj).sum();
        let conversion_pj: f64 = links.iter().map(|l| l.conversion_pj).sum();
        let total_pj = compute_pj + links.iter().map(|l| l.traffic.energy_pj).sum::<f64>();
        let throughput_words_per_ns = if run.elapsed_ps == 0 {
            0.0
        } else {
            internal_words as f64 / (run.elapsed_ps as f64 * 1e-3)
        };
        SpatialRunStats {
            direction,
            elapsed_ps: run.elapsed_ps,
            islands,
            links,
            internal_words,
            internal_burn: 0,
            eo_events,
            oe_events,
            total_send_stalls,
            total_recv_stalls,
            compute_pj,
            transport_pj,
            conversion_pj,
            total_pj,
            throughput_words_per_ns,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hetero_bridge::IslandTech;
    use crate::hetero_kernels::host;
    use crate::spatial_fabric::{SpatialLinkKind, SpatialLinkSpec};

    fn hosts() -> (Vec<(IslandSpec, Plan)>, SpatialChannel) {
        let stream = [vec![11, 22, 33]];
        let source = host(&stream, true);
        let sink = host(&stream, false);
        let mut a = IslandTech::Adiabatic2Lal.island("source");
        let mut b = IslandTech::Adiabatic2Lal.island("sink");
        a.clock.period_ps = 380;
        b.clock.period_ps = 100;
        let channel = SpatialChannel {
            from: (0, source.ports[0]),
            to: (1, sink.ports[0]),
            spec: SpatialLinkSpec::default_for(SpatialLinkKind::HybridBond, 1),
        };
        (vec![(a, source.plan), (b, sink.plan)], channel)
    }

    fn relay() -> SpatialFabricExecutor {
        let (plans, channel) = hosts();
        SpatialFabricExecutor::new(plans, &[channel]).unwrap()
    }

    #[test]
    fn restore_stall_only_edge_and_resume_calendar() {
        let mut exec = relay();
        assert!(!exec.advance(Dir::Forward, 9).unwrap());
        let state = exec.state();
        let stats = exec.stats();
        let horizon = exec.horizon().clone();
        assert_eq!(stats.elapsed_ps, 760);
        assert_eq!(horizon.internal_words, 1);
        assert_eq!(exec.commit_horizon("first", 1, 0).unwrap().words, [11]);
        assert!(!exec.advance(Dir::Forward, 1).unwrap());
        assert_eq!(exec.state(), state);
        assert_eq!(exec.stats().elapsed_ps, 800);
        assert_eq!(exec.stats().total_recv_stalls, stats.total_recv_stalls + 1);
        assert_eq!(exec.restore_pre_commit().unwrap(), state);
        assert_eq!(exec.stats(), stats);
        assert_eq!(exec.direction(), Dir::Forward);
        assert_eq!(exec.horizon(), &horizon);
        assert!(!exec.advance(Dir::Forward, 1).unwrap());
        assert_eq!(exec.state(), state);
        let resumed = exec.stats();
        assert_eq!(resumed.elapsed_ps, 800);
        exec.commit_horizon("again", 1, 0).unwrap();
        exec.run(Dir::Forward, 64).unwrap();
        assert_eq!(exec.restore_pre_commit().unwrap(), state);
        assert_eq!(exec.stats(), resumed);
        assert_eq!(exec.horizon(), &horizon);
        assert!(exec.restore_pre_commit().is_err());
    }

    #[test]
    fn restore_zero_tick_turn_preserves_backward_transfers() {
        let mut exec = relay();
        exec.run(Dir::Forward, 64).unwrap();
        assert!(!exec.advance(Dir::Backward, 6).unwrap());
        let state = exec.state();
        let stats = exec.stats();
        let horizon = exec.horizon().clone();
        assert!(state.channels[0].is_empty());
        assert_eq!(stats.internal_words, 1);
        assert_eq!(horizon.internal_words, 4);
        for _ in 0..2 {
            assert_eq!(exec.commit_horizon("partial", 1, 0).unwrap().words, [11]);
            assert!(!exec.advance(Dir::Forward, 0).unwrap());
            assert_eq!(exec.direction(), Dir::Forward);
            assert_eq!(exec.stats().elapsed_ps, 0);
            assert_eq!(exec.state(), state);
            assert_eq!(exec.restore_pre_commit().unwrap(), state);
            assert_eq!(exec.direction(), Dir::Backward);
            assert_eq!(exec.stats(), stats);
            assert_eq!(exec.horizon(), &horizon);
        }
        assert!(!exec.advance(Dir::Forward, 0).unwrap());
        assert_eq!(exec.horizon().internal_words, 4);
    }

    #[test]
    fn committed_prefix_survives_deadlock_and_fault_replay() {
        for fault in [false, true] {
            let (mut plans, channel) = hosts();
            if fault {
                plans[0].1.inputs[0].1.truncate(1);
            } else {
                plans[0].1.config.segments[0].slots.truncate(2);
            }
            let mut exec = SpatialFabricExecutor::new(plans, &[channel]).unwrap();
            let err = exec.advance(Dir::Forward, 64).unwrap_err();
            if fault {
                assert!(matches!(err, SpatialFabricError::Gals(GalsError::Fault(_))));
            } else {
                assert!(matches!(
                    err,
                    SpatialFabricError::Gals(GalsError::Deadlock { .. })
                ));
            }
            let state = exec.state();
            let stats = exec.stats();
            assert_eq!(exec.commit_horizon("prefix", 1, 0).unwrap().words, [11]);
            assert_eq!(exec.advance(Dir::Forward, 64), Err(err));
            assert!(!exec.advance(Dir::Forward, 0).unwrap());
            assert_eq!(exec.restore_pre_commit().unwrap(), state);
            assert_eq!(exec.stats(), stats);
            assert_eq!(exec.horizon().internal_words, 1);
        }
    }

    #[test]
    fn failed_replay_keeps_checkpoint_for_retry() {
        let mut exec = relay();
        assert!(!exec.advance(Dir::Forward, 9).unwrap());
        let state = exec.state();
        let stats = exec.stats();
        exec.commit_horizon("first", 1, 0).unwrap();
        exec.run(Dir::Forward, 64).unwrap();
        let end = exec.state();
        let committed = exec.horizon().clone();
        exec.plans[0].inputs[0].1[0] ^= 1;
        assert_eq!(
            exec.restore_pre_commit(),
            Err(SpatialFabricError::Invalid(
                "pre-commit checkpoint state mismatch"
            ))
        );
        assert_eq!(exec.state(), end);
        assert_eq!(exec.horizon(), &committed);
        exec.plans[0].inputs[0].1[0] ^= 1;
        assert_eq!(exec.restore_pre_commit().unwrap(), state);
        assert_eq!(exec.stats(), stats);
    }

    #[test]
    fn external_output_cannot_unsend_committed_words() {
        let (mut plans, channel) = hosts();
        let slots = &mut plans[1].1.config.segments[0].slots;
        slots.push(vec![slots[1][0].inverse()]);
        assert!(matches!(
            SpatialFabricExecutor::new(plans, &[channel]),
            Err(SpatialFabricError::Invalid("unsend on external output"))
        ));
    }
}
