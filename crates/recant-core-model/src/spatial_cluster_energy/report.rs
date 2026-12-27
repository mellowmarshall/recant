use recant_spice::tank_schema::PHASES;

use super::{Alignment, Profile, validate_phases};
use crate::spatial_cluster::{
    Execution, IslandOp, SchedulePolicy, SpatialCoreTopology, SpatialError, Verification,
    exec_backward, exec_forward, verify_schedule_invariance,
};

#[doc = "Require equal complete machines, pipeline state, event ledgers, samples,
transfer clocks and ordered channel logs. Kahn ready-set order can differ."]
pub fn check_lockstep(
    reference: &Execution<'_>,
    replay: &Execution<'_>,
) -> Result<(), SpatialError> {
    if !reference.agrees(replay) {
        return Err("stagger changed lockstep execution".to_owned().into());
    }
    Ok(())
}

#[doc = "One direction with independent synchronous and optimized phase sums."]
#[derive(Clone, Debug, PartialEq)]
pub struct LegScore {
    #[doc = "Which side of the commit boundary ran, and in which direction."]
    pub leg: &'static str,
    #[doc = "Common elapsed clocks, including waiting islands."]
    pub cycles: u64,
    #[doc = "Instructions checked against the scalar emulator."]
    pub retired: u64,
    #[doc = "IF, ID, EX, MEM, WB switching, in aJ."]
    pub stages_aj: [u64; 5],
    #[doc = "Held bits and remaining clocked circuits."]
    pub floor_aj: u64,
    #[doc = "Transport and endpoint costs."]
    pub bridge_aj: u64,
    #[doc = "Full cluster charge, before assigning phases."]
    pub total_aj: u64,
    #[doc = "Zero-stagger operation."]
    pub synchronous: Alignment,
    #[doc = "Best assignment found for this traversal."]
    pub optimized: Alignment,
}

impl LegScore {
    fn measure(
        leg: &'static str,
        run: &Execution<'_>,
        phases: usize,
    ) -> Result<Self, SpatialError> {
        let profile = Profile::capture(run)?;
        let loads = profile.loads(phases)?;
        let synchronous = loads.synchronous()?;
        let optimized = loads.optimize()?;
        let mut stages_aj = [0; 5];
        let mut floor_aj = 0;
        let mut bridge_aj = 0;
        for row in profile.islands.iter().flat_map(|x| &x.cycles) {
            floor_aj += row.floor_aj;
            bridge_aj += row.transfer.map_or(0, |t| t.energy_aj);
            for (sum, value) in stages_aj.iter_mut().zip(row.stages_aj) {
                *sum += value;
            }
        }
        if optimized.papr > synchronous.papr
            || floor_aj + bridge_aj + stages_aj.iter().sum::<u64>() != profile.total_aj
        {
            return Err("invalid cluster energy comparison".to_owned().into());
        }
        Ok(Self {
            leg,
            cycles: run.cycles(),
            retired: run.islands().iter().map(|i| i.events().retired).sum(),
            stages_aj,
            floor_aj,
            bridge_aj,
            total_aj: profile.total_aj,
            synchronous,
            optimized,
        })
    }

    fn stagger(&self, topology: &mut SpatialCoreTopology) {
        let width = PHASES / self.optimized.phase_aj.len();
        for (island, &offset) in topology.islands.iter_mut().zip(&self.optimized.offsets) {
            island.phase_offset_ticks = (width * offset) as u8;
        }
    }
}

#[doc = "A verified comparison for one topology and one clock family."]
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub(super) name: String,
    pub(super) phases: usize,
    pub(super) pairs: usize,
    pub(super) horizon: Option<u32>,
    pub(super) legs: Vec<LegScore>,
}

fn reversible(
    t: &SpatialCoreTopology,
    limit: u64,
    phases: usize,
    prefix: bool,
) -> Result<(usize, Vec<LegScore>), SpatialError> {
    let Verification {
        forward,
        backward,
        pairs,
    } = verify_schedule_invariance(t, limit)?;
    let names = if prefix {
        ["prefix forward", "prefix backward"]
    } else {
        ["forward", "backward"]
    };
    let mut shifted = t.clone();
    let mut legs = Vec::new();
    for (name, run) in names.into_iter().zip([&forward, &backward]) {
        let score = LegScore::measure(name, run, phases)?;
        score.stagger(&mut shifted);
        let replay = exec_forward(&shifted, SchedulePolicy::RoundRobin, limit)?;
        check_lockstep(&forward, &replay)?;
        check_lockstep(
            &backward,
            &exec_backward(&replay, SchedulePolicy::ConsumerFirst)?,
        )?;
        legs.push(score);
    }
    Ok((pairs, legs))
}

fn committed(
    t: &SpatialCoreTopology,
    channel: u32,
    limit: u64,
    phases: usize,
) -> Result<LegScore, SpatialError> {
    let reference = exec_forward(t, SchedulePolicy::RoundRobin, limit)?;
    let score = LegScore::measure("committed forward", &reference, phases)?;
    let mut shifted = t.clone();
    score.stagger(&mut shifted);
    for topology in [t, &shifted] {
        for policy in SchedulePolicy::ALL {
            let run = exec_forward(topology, policy, limit)?;
            check_lockstep(&reference, &run)?;
            for reverse in SchedulePolicy::ALL {
                match exec_backward(&run, reverse) {
                    Err(SpatialError::IrreversibleCommit(id)) if id == channel => (),
                    Err(e) => return Err(e),
                    Ok(_) => return Err("crossed commit horizon".to_owned().into()),
                }
            }
        }
    }
    Ok(score)
}

impl Comparison {
    #[doc = "Run both directions and replay each optimized assignment. For a
terminal send/commit pair, verify the reversible prefix separately. The
actual committed traversal must refuse every inverse schedule."]
    pub fn run(
        name: &str,
        topology: &SpatialCoreTopology,
        phases: usize,
        limit: u64,
    ) -> Result<Self, SpatialError> {
        validate_phases(phases)?;
        topology.validate()?;
        let mut zero = topology.clone();
        for island in &mut zero.islands {
            island.phase_offset_ticks = 0;
        }
        let horizon = zero.islands.iter().find_map(|i| match i.program.last() {
            Some(IslandOp::Commit { channel }) => Some(*channel),
            _ => None,
        });
        let (pairs, legs) = if let Some(channel) = horizon {
            let mut prefix = zero.clone();
            let bridge = prefix.bridges.iter().find(|b| b.id == channel).unwrap();
            for island in &mut prefix.islands {
                if island.id == bridge.src
                    && !matches!(island.program.last(),
                    Some(IslandOp::Send {channel: id, ..}) if *id == channel)
                {
                    return Err(SpatialError::IrreversibleCommit(channel));
                }
                if island.id == bridge.src || island.id == bridge.dst {
                    island.program.pop();
                }
            }
            let (pairs, mut legs) = reversible(&prefix, limit, phases, true)?;
            legs.push(committed(&zero, channel, limit, phases)?);
            (pairs, legs)
        } else {
            reversible(&zero, limit, phases, false)?
        };
        Ok(Self {
            name: name.into(),
            phases,
            pairs,
            horizon,
            legs,
        })
    }

    #[doc = "In execution order, with a separate forward-only row for a terminal commitment."]
    pub fn legs(&self) -> &[LegScore] {
        &self.legs
    }
}

#[doc = "Scorecards in caller order. Only checked runs can produce rows."]
#[derive(Debug)]
pub struct Scorecard(pub(super) Vec<Comparison>);

impl Scorecard {
    #[doc = "Collect verified comparisons for deterministic output."]
    pub fn new(rows: Vec<Comparison>) -> Result<Self, SpatialError> {
        if rows.is_empty() {
            return Err(SpatialError::EmptyTopology);
        }
        Ok(Self(rows))
    }
}
