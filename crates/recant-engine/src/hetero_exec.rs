//! Reversible heterogeneous GALS execution. [I] UNCALIBRATED clocks and
//! energy affect the calendar and ledger only. Port transfers and ALU
//! operations use the same bit-exact arrays in every domain.

use std::collections::BTreeSet;

use crate::gals_exec::{Dir, GalsError, GalsExecutor, GalsState, IslandStats};
use crate::hetero_bridge::{Bridge, BridgeStats, IslandSpec, Transceiver, valid_price};
use crate::kernels::Plan;
use crate::op::Op;

/// One island in a single traversal.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandRun {
    /// Identity and [I] UNCALIBRATED operating point.
    pub spec: IslandSpec,
    /// Issued cycles and blocked edges.
    pub ticks: IslandStats,
    /// Committed PE operations, excluding padding.
    pub issued_ops: u128,
    /// [I] UNCALIBRATED time through this island's last cycle, ps.
    pub elapsed_ps: u128,
    /// [I] UNCALIBRATED dynamic compute energy, pJ.
    pub compute_pj: f64,
}

/// Measurements since the last change of direction.
#[derive(Clone, Debug, PartialEq)]
pub struct HeteroRun {
    /// Direction of this traversal.
    pub direction: Dir,
    /// [I] UNCALIBRATED global makespan, ps.
    pub elapsed_ps: u128,
    /// In construction order.
    pub islands: Vec<IslandRun>,
    /// In connection order, with actual launch directions.
    pub bridges: Vec<BridgeStats>,
    /// Total electrical-to-optical conversions.
    pub eo_events: u128,
    /// Total optical-to-electrical conversions.
    pub oe_events: u128,
    /// [I] UNCALIBRATED dynamic compute plus transport and conversion, pJ.
    pub total_pj: f64,
}

impl HeteroRun {
    /// Count both types of conversion once per transmitted word.
    pub fn eoe_events(&self) -> u128 {
        self.eo_events + self.oe_events
    }
}

/// The GALS FIFOs are the only bridge queues. Snapshots include pending
/// words and their remaining flight times, even on a partial traversal.
pub struct HeteroExecutor {
    machine: GalsExecutor,
    islands: Vec<IslandSpec>,
    bridges: Vec<Bridge>,
    tx: Transceiver,
}

type Port = (usize, usize);

/// Collect both sides independently, allowing full duplex. An inverse move
/// anywhere in the forward program disqualifies that side of the port.
fn check_ports(plans: &[(IslandSpec, Plan)], bridges: &[Bridge]) -> Result<(), GalsError> {
    let mut required = BTreeSet::<(Port, bool)>::new();
    for b in bridges {
        required.insert((b.from, true));
        required.insert((b.to, false));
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
                    return Err(GalsError::Invalid("inverse move on bridge"));
                }
                missing.remove(&side);
            }
        }
    }
    if !missing.is_empty() {
        return Err(GalsError::Invalid("missing or misdirected bridge port"));
    }
    Ok(())
}

impl HeteroExecutor {
    /// Validate the entire topology before issuing an edge. Unbound ports
    /// remain local to their island. Model a converting host interface by
    /// connecting an explicit electrical producer or consumer.
    pub fn new(
        plans: Vec<(IslandSpec, Plan)>,
        bridges: &[Bridge],
        tx: Transceiver,
    ) -> Result<Self, GalsError> {
        tx.validate()?;
        let mut names = BTreeSet::new();
        for (spec, _) in &plans {
            if spec.name.trim().is_empty()
                || !names.insert(&spec.name)
                || !valid_price(spec.pj_per_op)
            {
                return Err(GalsError::Invalid("island name or energy"));
            }
        }
        check_ports(&plans, bridges)?;
        let (islands, plans): (Vec<_>, Vec<_>) = plans
            .into_iter()
            .map(|(spec, plan)| {
                let clock = spec.clock;
                (spec, (clock, plan))
            })
            .unzip();
        let routes = bridges.iter().map(|b| (b.from, b.to, b));
        let machine = GalsExecutor::connect(plans, routes, |b, _, _| b.channel(&islands, tx))?;
        Ok(Self {
            machine,
            islands,
            bridges: bridges.to_vec(),
            tx,
        })
    }

    /// All reversible state, including both host FIFOs on every port.
    pub fn state(&self) -> GalsState {
        self.machine.state()
    }

    /// Attempt up to the given number of edges, resuming or inverting a prefix.
    pub fn advance(&mut self, dir: Dir, max_ticks: u64) -> Result<bool, GalsError> {
        self.machine.advance(dir, max_ticks)
    }

    /// Require the requested traversal to finish within the edge budget.
    pub fn run(&mut self, dir: Dir, max_ticks: u64) -> Result<(), GalsError> {
        self.machine.run(dir, max_ticks)
    }

    /// Read committed work only. Stalls consume wall time without issuing
    /// operations or charging a second launch.
    pub fn stats(&self) -> HeteroRun {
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
                IslandRun {
                    spec: spec.clone(),
                    ticks,
                    issued_ops,
                    elapsed_ps,
                    compute_pj: issued_ops as f64 * spec.pj_per_op,
                }
            })
            .collect();
        let bridges: Vec<_> = self
            .bridges
            .iter()
            .zip(run.links)
            .map(|(b, traffic)| b.stats(direction, &self.islands, self.tx, traffic))
            .collect();
        HeteroRun {
            direction,
            elapsed_ps: run.elapsed_ps,
            eo_events: bridges.iter().map(|b| u128::from(b.eo_events)).sum(),
            oe_events: bridges.iter().map(|b| u128::from(b.oe_events)).sum(),
            total_pj: islands.iter().map(|i| i.compute_pj).sum::<f64>()
                + bridges.iter().map(|b| b.traffic.energy_pj).sum::<f64>(),
            islands,
            bridges,
        }
    }
}
